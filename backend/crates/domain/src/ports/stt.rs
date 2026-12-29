//! Port of the dictation feature (ADR 0023): the speech-to-text engine.

use async_trait::async_trait;

use crate::ports::{Chunks, OneChunk};
use crate::stt::{TranscribeError, Transcription};

/// What the chunks of an [`AudioStream`] add up to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioEncoding {
    /// A WAV file, cut anywhere.
    Wav,
    /// Bare samples: 16-bit little-endian PCM, 16 kHz, mono.
    Pcm16kMono,
}

/// Audio going into a transcriber.
pub struct AudioStream {
    pub encoding: AudioEncoding,
    pub chunks: Box<dyn Chunks<Vec<u8>>>,
}

impl AudioStream {
    /// A whole WAV file as one chunk.
    #[must_use]
    pub fn wav(wav: Vec<u8>) -> Self {
        Self {
            encoding: AudioEncoding::Wav,
            chunks: OneChunk::boxed(wav),
        }
    }

    /// Waits for the whole stream and returns it as one WAV file, for the
    /// engines that only take a finished recording.
    pub async fn into_wav(mut self) -> Vec<u8> {
        let mut audio = Vec::new();
        while let Some(chunk) = self.chunks.next().await {
            audio.extend_from_slice(&chunk);
        }
        match self.encoding {
            AudioEncoding::Wav => audio,
            AudioEncoding::Pcm16kMono => {
                // Half a sample is not audio: a chunk may split one, the
                // whole recording may not end with one.
                audio.truncate(audio.len() & !1);
                wav_16k_mono(&audio)
            }
        }
    }
}

/// Puts the 44-byte header of 16 kHz mono 16-bit PCM in front of `pcm`.
fn wav_16k_mono(pcm: &[u8]) -> Vec<u8> {
    const RATE: u32 = 16_000;
    // An utterance is far below the 4 GiB a WAV can declare.
    let len = u32::try_from(pcm.len()).unwrap_or(u32::MAX - 36);
    let mut wav = Vec::with_capacity(44 + pcm.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&RATE.to_le_bytes());
    wav.extend_from_slice(&(RATE * 2).to_le_bytes()); // bytes per second
    wav.extend_from_slice(&2u16.to_le_bytes()); // bytes per sample
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&len.to_le_bytes());
    wav.extend_from_slice(pcm);
    wav
}

/// What an engine says about a recording while it hears it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TranscriptEvent {
    /// A guess at the segment being heard. A later event replaces it: it is
    /// never part of the transcript.
    Partial(String),
    /// A whole segment, settled: not a delta to append to an earlier event.
    /// The transcript is the final segments in order.
    Final(Transcription),
}

/// The text of a recording as it is recognised. An `Err` ends the stream.
pub type TranscriptStream = Box<dyn Chunks<Result<TranscriptEvent, TranscribeError>>>;

/// A speech-to-text engine. Any engine with an OpenAI-compatible transcription
/// API (or another protocol, behind another adapter) can sit behind it.
#[async_trait]
pub trait SpeechTranscriber: Send + Sync {
    /// Whether the engine answers right now (a cheap probe, for readiness).
    /// Adapters without a way to ask assume it does.
    async fn is_up(&self) -> bool {
        true
    }

    /// Audio in, text out. `language` is an ISO 639-1 code; `None` lets the
    /// engine detect it. Must not keep the audio nor log what it hears. A
    /// failure may come out of the call or of the stream.
    async fn transcribe_stream(
        &self,
        audio: AudioStream,
        language: Option<&str>,
    ) -> Result<TranscriptStream, TranscribeError>;

    /// Transcribes a whole WAV file: the final segments of the stream collected
    /// into one text, with the first language reported.
    async fn transcribe(
        &self,
        wav: &[u8],
        language: Option<&str>,
    ) -> Result<Transcription, TranscribeError> {
        let events = self
            .transcribe_stream(AudioStream::wav(wav.to_vec()), language)
            .await?;
        collect_finals(events).await
    }
}

/// The final segments of a transcript stream as one text, with the first
/// language reported.
pub async fn collect_finals(
    mut events: TranscriptStream,
) -> Result<Transcription, TranscribeError> {
    let mut whole = Transcription {
        text: String::new(),
        language: None,
    };
    while let Some(event) = events.next().await {
        let TranscriptEvent::Final(segment) = event? else {
            continue;
        };
        if !whole.text.is_empty() && !segment.text.is_empty() {
            whole.text.push(' ');
        }
        whole.text.push_str(&segment.text);
        whole.language = whole.language.or(segment.language);
    }
    Ok(whole)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::chunks::testing::{queued, ready};

    fn audio(encoding: AudioEncoding, chunks: &[&[u8]]) -> AudioStream {
        AudioStream {
            encoding,
            chunks: queued(chunks.iter().map(|c| c.to_vec())),
        }
    }

    // An item of the stream, which carries a `Result`.
    #[allow(clippy::unnecessary_wraps)]
    fn segment(text: &str, language: Option<&str>) -> Result<TranscriptEvent, TranscribeError> {
        Ok(TranscriptEvent::Final(Transcription {
            text: text.into(),
            language: language.map(str::to_owned),
        }))
    }

    #[test]
    fn wav_chunks_are_joined_as_they_are() {
        let whole = audio(AudioEncoding::Wav, &[b"RIF", b"F---", b"-"]);
        assert_eq!(ready(whole.into_wav()), b"RIFF----");
    }

    #[test]
    fn pcm_chunks_get_one_header_even_when_a_sample_is_split() {
        let whole = audio(AudioEncoding::Pcm16kMono, &[&[1], &[0, 2], &[0]]);
        assert_eq!(ready(whole.into_wav()), wav_16k_mono(&[1, 0, 2, 0]));
    }

    #[test]
    fn a_trailing_odd_byte_of_pcm_is_dropped() {
        let whole = audio(AudioEncoding::Pcm16kMono, &[&[1, 0], &[2]]);
        assert_eq!(ready(whole.into_wav()), wav_16k_mono(&[1, 0]));
    }

    #[test]
    fn only_final_segments_make_the_transcript() {
        let events = queued([
            Ok(TranscriptEvent::Partial("on".into())),
            segment("one", None),
            segment("", None),
            Ok(TranscriptEvent::Partial("tw".into())),
            segment("two", Some("it")),
            segment("three", Some("en")),
        ]);
        let whole = ready(collect_finals(events)).unwrap();
        assert_eq!(whole.text, "one two three");
        assert_eq!(whole.language.as_deref(), Some("it"));
    }

    #[test]
    fn a_failure_after_a_segment_fails_the_transcript() {
        let events = queued([
            segment("one", None),
            Err(TranscribeError::Failed("lost".into())),
        ]);
        assert!(matches!(
            ready(collect_finals(events)),
            Err(TranscribeError::Failed(_))
        ));
    }

    #[test]
    fn a_wav_header_is_put_in_front_of_pcm() {
        let wav = wav_16k_mono(&[1, 0, 2, 0]);
        assert_eq!(wav.len(), 48);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(wav[4..8], 40u32.to_le_bytes());
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(wav[24..28], 16_000u32.to_le_bytes());
        assert_eq!(wav[40..44], 4u32.to_le_bytes());
        assert_eq!(wav[44..], [1, 0, 2, 0]);
    }
}
