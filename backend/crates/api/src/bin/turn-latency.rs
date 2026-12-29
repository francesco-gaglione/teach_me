//! Measures one turn of the voice call on the real adapters: speech-to-text,
//! the first sentence of the LLM reply, speech of that sentence (task 1.3 of
//! `build-turn-based-voice-call`). Every run calls paid services.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use anyhow::{Context, bail};
use api::config::Config;
use domain::llm::{LlmEvent, LlmMessage, LlmProvider, LlmRequest, LlmRole, MessageRole, Usage};
use domain::{
    AudioEncoding, AudioStream, ContentLanguage, OneChunk, SpeechSynthesizer, SpeechTranscriber,
    SynthesizedClip, TranscriptEvent, Voice,
};
use infrastructure::anthropic::openrouter_model_id;
use infrastructure::{
    AnthropicProvider, ElevenLabsSynthesizer, ElevenLabsTranscriber, ElevenLabsVoiceListConfig,
    ElevenLabsVoiceLister, VOICE_PREFIX,
};

const USAGE: &str = "usage:
  turn-latency --make-utterance TEXT --input FILE [--voice ID]
  turn-latency --input FILE [--turns N] [--model ID] [--voice ID]

  --input FILE           learner utterance: WAV, or raw PCM 16 kHz mono s16le.
                         With --make-utterance it is the file to write
                         (WAV if it ends in .wav, raw PCM otherwise)
  --make-utterance TEXT  speak TEXT with ElevenLabs and convert it with ffmpeg
  --turns N              turns to measure (default 5)
  --model ID             LLM model (default: the tutor role of the configuration)
  --voice ID             ElevenLabs voice id (default:
                         TEACH_ME_ELEVENLABS_TTS_DEFAULT_VOICE, else the first
                         Italian voice of the account)
  --config FILE          server configuration file (default: TEACH_ME_CONFIG,
                         else teach_me.toml if it exists)

environment: TEACH_ME_ELEVENLABS_API_KEY, TEACH_ME_ANTHROPIC_API_KEY, and the
server's optional TEACH_ME_ELEVENLABS_URL, TEACH_ME_ELEVENLABS_STT_MODEL,
TEACH_ME_ELEVENLABS_TTS_MODEL.

WARNING: every run calls paid services.";

const SYSTEM_PROMPT: &str = "Sei un insegnante in una chiamata vocale con uno studente. \
Rispondi in italiano, con frasi brevi e naturali, come parlando: niente elenchi, \
simboli o formattazione. Tre o quattro frasi al massimo, la prima corta.";

/// Required by the configuration loader but unused here: no database is opened.
const UNUSED_SECRET_KEY: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

#[derive(Debug, Default)]
struct Args {
    input: Option<PathBuf>,
    make_utterance: Option<String>,
    turns: usize,
    model: Option<String>,
    voice: Option<String>,
    config: Option<PathBuf>,
}

/// `None` when help was asked for.
fn parse_args(raw: impl IntoIterator<Item = String>) -> anyhow::Result<Option<Args>> {
    let mut args = Args {
        turns: 5,
        ..Args::default()
    };
    let mut it = raw.into_iter();
    while let Some(flag) = it.next() {
        if flag == "--help" || flag == "-h" {
            return Ok(None);
        }
        let mut value = || {
            it.next()
                .with_context(|| format!("{flag} needs a value\n{USAGE}"))
        };
        match flag.as_str() {
            "--input" => args.input = Some(value()?.into()),
            "--make-utterance" => args.make_utterance = Some(value()?),
            "--turns" => {
                args.turns = value()?
                    .parse()
                    .ok()
                    .filter(|n| *n > 0)
                    .context("--turns must be a positive integer")?;
            }
            "--model" => args.model = Some(value()?),
            "--voice" => args.voice = Some(value()?),
            "--config" => args.config = Some(value()?.into()),
            other => bail!("unknown argument `{other}`\n{USAGE}"),
        }
    }
    Ok(Some(args))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let Some(args) = parse_args(std::env::args().skip(1))? else {
        println!("{USAGE}");
        return Ok(());
    };
    // The adapters only log the HTTP status of a refusal: show it.
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .with_writer(std::io::stderr)
        .init();

    let input = args
        .input
        .clone()
        .with_context(|| format!("--input is required\n{USAGE}"))?;
    let config = load_config(args.config.as_deref())?;
    let Some(tts_config) = config.elevenlabs_tts.clone() else {
        bail!("TEACH_ME_ELEVENLABS_API_KEY is not set");
    };

    if let Some(text) = &args.make_utterance {
        let (tts, voice) = synthesizer(tts_config, args.voice.as_deref()).await?;
        let clip = tts
            .synthesize(text, &voice, ContentLanguage::It)
            .await
            .context("text-to-speech")?;
        decode_to_16k(&clip, &input)?;
        println!(
            "wrote {} ({} ms, {} characters synthesized)",
            input.display(),
            clip.duration_ms,
            text.chars().count()
        );
        return Ok(());
    }

    let stt_config = config
        .elevenlabs_stt
        .clone()
        .context("TEACH_ME_ELEVENLABS_API_KEY is not set")?;
    let mut llm_config = config.llm.anthropic.clone();
    if llm_config.api_key.is_none() {
        bail!("TEACH_ME_ANTHROPIC_API_KEY is not set");
    }
    let openrouter = config.llm.provider_kind == "openrouter";
    let tutor = llm_config
        .roles
        .get_mut(&LlmRole::Tutor)
        .context("no tutor role in the configuration")?;
    if let Some(model) = &args.model {
        tutor.model = if openrouter {
            openrouter_model_id(model)
        } else {
            model.clone()
        };
    }
    let model = tutor.model.clone();
    let effort = tutor.effort.clone().unwrap_or_else(|| "default".into());

    let audio =
        std::fs::read(&input).with_context(|| format!("cannot read {}", input.display()))?;
    let encoding = if audio.starts_with(b"RIFF") {
        AudioEncoding::Wav
    } else {
        AudioEncoding::Pcm16kMono
    };

    println!(
        "stt model {}, llm model {model} (effort {effort}), tts model {}, {} bytes of audio",
        stt_config.model,
        tts_config.model,
        audio.len()
    );
    let stt = ElevenLabsTranscriber::new(stt_config).context("speech-to-text")?;
    let llm = AnthropicProvider::new(llm_config).context("LLM provider")?;
    let (tts, voice) = synthesizer(tts_config, args.voice.as_deref()).await?;
    let pipeline = Pipeline {
        stt,
        llm,
        tts,
        voice,
    };

    let mut turns = Vec::with_capacity(args.turns);
    for n in 1..=args.turns {
        let turn = pipeline
            .turn(audio.clone(), encoding)
            .await
            .with_context(|| format!("turn {n}"))?;
        print_turn(n, &turn);
        turns.push(turn);
    }
    print_summary(&turns);
    Ok(())
}

/// The server's configuration, so that URLs, models and keys are read the same way.
fn load_config(flag: Option<&Path>) -> anyhow::Result<Config> {
    let file = flag
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os("TEACH_ME_CONFIG").map(PathBuf::from))
        .or_else(|| Some(PathBuf::from("teach_me.toml")).filter(|p| p.exists()));
    Config::load(file.as_deref(), |name| {
        std::env::var(name)
            .ok()
            .or_else(|| (name == "TEACH_ME_SECRET_KEY").then(|| UNUSED_SECRET_KEY.to_owned()))
    })
    .context("invalid configuration")
}

/// The adapter starts with no voices (the server fetches them at runtime).
async fn synthesizer(
    config: infrastructure::ElevenLabsTtsConfig,
    flag: Option<&str>,
) -> anyhow::Result<(ElevenLabsSynthesizer, String)> {
    let preferred = flag.map_or_else(
        || config.default_voice.clone(),
        |id| {
            if id.starts_with(VOICE_PREFIX) {
                id.to_owned()
            } else {
                format!("{VOICE_PREFIX}{id}")
            }
        },
    );
    let voices = if preferred.is_empty() {
        let mut list = ElevenLabsVoiceListConfig::new(config.api_key.clone());
        list.base_url.clone_from(&config.base_url);
        ElevenLabsVoiceLister::new(&list)
            .context("voice list")?
            .list_italian()
            .await
            .context("voice list")?
    } else {
        vec![Voice {
            id: preferred,
            label: "harness".into(),
        }]
    };
    let tts = ElevenLabsSynthesizer::new(config).context("text-to-speech")?;
    tts.set_voices(voices);
    let voice = tts.default_voice();
    if voice.is_empty() {
        bail!("no usable voice: pass --voice");
    }
    Ok((tts, voice))
}

/// `ffmpeg` turns the Ogg Opus clip into what the app would record.
fn decode_to_16k(clip: &SynthesizedClip, out: &Path) -> anyhow::Result<()> {
    let format = if out.extension().is_some_and(|e| e == "wav") {
        "wav"
    } else {
        "s16le"
    };
    let mut ffmpeg = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i", "pipe:0"])
        .args([
            "-ar",
            "16000",
            "-ac",
            "1",
            "-c:a",
            "pcm_s16le",
            "-f",
            format,
        ])
        .arg(out)
        .stdin(Stdio::piped())
        .spawn()
        .context("cannot run ffmpeg: is it installed?")?;
    ffmpeg
        .stdin
        .take()
        .context("ffmpeg has no stdin")?
        .write_all(&clip.audio)
        .context("cannot send the audio to ffmpeg")?;
    let status = ffmpeg.wait().context("ffmpeg")?;
    if !status.success() {
        bail!("ffmpeg failed: {status}");
    }
    Ok(())
}

struct Pipeline {
    stt: ElevenLabsTranscriber,
    llm: AnthropicProvider,
    tts: ElevenLabsSynthesizer,
    voice: String,
}

struct Turn {
    stt_ms: u128,
    llm_first_token_ms: u128,
    llm_first_sentence_ms: u128,
    tts_ms: u128,
    transcript: String,
    sentence: String,
    usage: Usage,
}

impl Turn {
    /// The stages in sequence. The rest of the LLM reply is read between the
    /// last two only to get the usage, so wall-clock time would overstate it.
    fn total_ms(&self) -> u128 {
        self.stt_ms + self.llm_first_sentence_ms + self.tts_ms
    }
}

impl Pipeline {
    async fn turn(&self, audio: Vec<u8>, encoding: AudioEncoding) -> anyhow::Result<Turn> {
        let started = Instant::now();
        let mut events = self
            .stt
            .transcribe_stream(
                AudioStream {
                    encoding,
                    chunks: OneChunk::boxed(audio),
                },
                Some("it"),
            )
            .await
            .context("speech-to-text")?;
        let mut transcript = String::new();
        while let Some(event) = events.next().await {
            if let TranscriptEvent::Final(segment) = event.context("speech-to-text")? {
                transcript.push_str(&segment.text);
            }
        }
        let stt_ms = started.elapsed().as_millis();
        if transcript.trim().is_empty() {
            bail!("speech-to-text returned no text");
        }

        let mut request = LlmRequest::new(LlmRole::Tutor, "harness.turn_latency");
        request.system.push(domain::llm::SystemBlock {
            text: SYSTEM_PROMPT.to_owned(),
            cache_breakpoint: false,
        });
        request
            .messages
            .push(LlmMessage::text(MessageRole::User, transcript.clone()));
        let started = Instant::now();
        let mut stream = self.llm.stream(request).await.context("LLM")?;
        let mut reply = String::new();
        let mut first_token = None;
        let mut first_sentence = None;
        let mut usage = Usage::default();
        while let Some(event) = stream.next().await {
            match event.context("LLM")? {
                LlmEvent::TextDelta { text, .. } if !text.is_empty() => {
                    first_token.get_or_insert_with(|| started.elapsed().as_millis());
                    reply.push_str(&text);
                    if first_sentence.is_none()
                        && let Some(end) = sentence_end(&reply)
                    {
                        first_sentence =
                            Some((started.elapsed().as_millis(), reply[..end].to_owned()));
                    }
                }
                LlmEvent::Usage(u) | LlmEvent::Finished { usage: u, .. } => usage = u,
                _ => {}
            }
        }
        let llm_first_token_ms = first_token.context("the LLM sent no text")?;
        // A reply that ends without a space after its punctuation is one sentence.
        let (llm_first_sentence_ms, sentence) =
            first_sentence.unwrap_or_else(|| (started.elapsed().as_millis(), reply));
        let sentence = sentence.trim().to_owned();

        let started = Instant::now();
        let mut clips = self
            .tts
            .synthesize_stream(
                OneChunk::boxed(sentence.clone()),
                &self.voice,
                ContentLanguage::It,
            )
            .await
            .context("text-to-speech")?;
        clips
            .next()
            .await
            .context("text-to-speech sent no audio")?
            .context("text-to-speech")?;
        let tts_ms = started.elapsed().as_millis();

        Ok(Turn {
            stt_ms,
            llm_first_token_ms,
            llm_first_sentence_ms,
            tts_ms,
            transcript,
            sentence,
            usage,
        })
    }
}

/// Byte length of the first sentence, once the character after its `.`, `?` or
/// `!` has arrived and is a space (so that `3.14` is not cut).
fn sentence_end(text: &str) -> Option<usize> {
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if matches!(c, '.' | '?' | '!') && chars.peek().is_some_and(|(_, n)| n.is_whitespace()) {
            return Some(i + 1);
        }
    }
    None
}

/// Nearest-rank percentile of a non-empty list.
fn percentile(values: &[u128], percent: usize) -> u128 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let rank = (sorted.len() * percent).div_ceil(100).max(1);
    sorted[rank - 1]
}

fn print_turn(n: usize, turn: &Turn) {
    println!(
        "turn {n}: stt_ms={} llm_first_token_ms={} llm_first_sentence_ms={} tts_ms={} total_to_first_audio_ms={}",
        turn.stt_ms,
        turn.llm_first_token_ms,
        turn.llm_first_sentence_ms,
        turn.tts_ms,
        turn.total_ms()
    );
    println!("  heard: {}", turn.transcript);
    println!("  said:  {}", turn.sentence);
    println!(
        "  tts_chars={} input_tokens={} output_tokens={} thinking_tokens={} cache_read={} cache_write={}",
        turn.sentence.chars().count(),
        turn.usage.input_tokens,
        turn.usage.output_tokens,
        turn.usage.thinking_tokens,
        turn.usage.cache_read_tokens,
        turn.usage.cache_write_tokens
    );
}

fn print_summary(turns: &[Turn]) {
    type Stage = fn(&Turn) -> u128;
    let stages: [(&str, Stage); 5] = [
        ("stt_ms", |t| t.stt_ms),
        ("llm_first_token_ms", |t| t.llm_first_token_ms),
        ("llm_first_sentence_ms", |t| t.llm_first_sentence_ms),
        ("tts_ms", |t| t.tts_ms),
        ("total_to_first_audio_ms", Turn::total_ms),
    ];
    println!("\n{:<26}{:>8}{:>8}", "", "median", "p90");
    for (name, stage) in stages {
        let values: Vec<u128> = turns.iter().map(stage).collect();
        println!(
            "{name:<26}{:>8}{:>8}",
            percentile(&values, 50),
            percentile(&values, 90)
        );
    }
    let chars: usize = turns.iter().map(|t| t.sentence.chars().count()).sum();
    let input: u32 = turns.iter().map(|t| t.usage.input_tokens).sum();
    let output: u32 = turns.iter().map(|t| t.usage.output_tokens).sum();
    println!("\ntotals: tts_chars={chars} input_tokens={input} output_tokens={output}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sentence_ends_at_punctuation_followed_by_a_space() {
        assert_eq!(sentence_end("Vale 3.14 circa. Poi"), Some(16));
        assert_eq!(sentence_end("Perch\u{e9}? S\u{ec}"), Some(8));
        assert_eq!(sentence_end("Bene."), None);
    }

    #[test]
    fn percentiles_use_the_nearest_rank() {
        let values = [50, 10, 40, 20, 30];
        assert_eq!(percentile(&values, 50), 30);
        assert_eq!(percentile(&values, 90), 50);
        assert_eq!(percentile(&[7], 90), 7);
    }
}
