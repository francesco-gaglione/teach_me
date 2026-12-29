//! `SpeechSynthesizer` over `ElevenLabs` (`POST {base}/v1/text-to-speech/{voice_id}`).
//!
//! The text leaves the home server here, so the adapter logs only the kind of
//! a failure: never the key, the text or the body of an error.
//!
//! Raw PCM (`pcm_24000`: 16-bit little-endian mono) is requested instead of
//! the native `opus_48000_*`: that one is a bare Opus stream without the exact
//! duration the port promises, and 24 kHz is what the shared encoder takes.
//! The PCM goes through the same Ogg Opus encoder as the local engine, so
//! every stored clip has one format and its duration is exact.

use std::collections::HashSet;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use domain::{Chunks, OneChunk, SpeechStream, join_text};
use domain::{
    ContentLanguage, EngineInfo, Secret, SpeechError, SpeechSynthesizer, SynthesizedClip, Voice,
};
use serde_json::json;

use super::opus::{BITRATE, SAMPLE_RATE, encode_ogg_opus};
use crate::elevenlabs::{ClientError, client, root_url};

const ENGINE: &str = "elevenlabs";
/// Prefix of the ids of the configured voices; the rest is the `ElevenLabs` id.
pub const VOICE_PREFIX: &str = "elevenlabs.";
/// 24 kHz is [`SAMPLE_RATE`], so no resampling; 44.1 kHz PCM needs the Pro tier.
const OUTPUT_FORMAT: &str = "pcm_24000";

/// Voice settings sent with every request: fixed, and part of the cache key,
/// so the stored settings of a voice (editable on the website) cannot change
/// the audio behind a key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceSettings {
    pub stability: f32,
    pub similarity_boost: f32,
    pub style: f32,
    pub speed: f32,
    pub use_speaker_boost: bool,
}

impl Default for VoiceSettings {
    fn default() -> Self {
        // The documented defaults, spelled out on purpose.
        Self {
            stability: 0.5,
            similarity_boost: 0.75,
            style: 0.0,
            speed: 1.0,
            use_speaker_boost: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ElevenLabsTtsConfig {
    /// Base URL, without `/v1/...` (regional hosts, a fake server in tests).
    pub base_url: String,
    /// Sent only in the `xi-api-key` header; `Debug` redacts it.
    pub api_key: Secret,
    pub model: String,
    /// The voices at start, usually none: the list is fetched and replaced at
    /// runtime ([`SpeechSynthesizer::set_voices`]). Ids are
    /// `elevenlabs.<ElevenLabs voice id>`.
    pub voices: Vec<Voice>,
    /// The preferred default; used only while it is in the current list,
    /// else the first voice is the default (ADR 0025 §3).
    pub default_voice: String,
    /// Best-effort determinism on the `ElevenLabs` side (0..=4294967295).
    pub seed: u32,
    pub voice_settings: VoiceSettings,
    pub connect_timeout: Duration,
    pub request_timeout: Duration,
}

impl ElevenLabsTtsConfig {
    pub const DEFAULT_BASE_URL: &'static str = "https://api.elevenlabs.io";
    /// Best quality of the multilingual models; it infers the language from
    /// the text and does not take `language_code`.
    pub const DEFAULT_MODEL: &'static str = "eleven_multilingual_v2";
    pub const DEFAULT_SEED: u32 = 42;

    #[must_use]
    pub fn new(api_key: Secret, voices: Vec<Voice>, default_voice: impl Into<String>) -> Self {
        Self {
            base_url: Self::DEFAULT_BASE_URL.to_owned(),
            api_key,
            model: Self::DEFAULT_MODEL.to_owned(),
            voices,
            default_voice: default_voice.into(),
            seed: Self::DEFAULT_SEED,
            voice_settings: VoiceSettings::default(),
            connect_timeout: Duration::from_secs(5),
            // A paragraph takes seconds; a hung call must not stall the queue.
            request_timeout: Duration::from_secs(90),
        }
    }

    /// Checks URL, model and voices, so a mistake stops the start instead of
    /// failing a clip later.
    pub fn validate(&self) -> Result<(), ElevenLabsTtsBuildError> {
        root_url(&self.base_url).ok_or(ElevenLabsTtsBuildError::InvalidUrl)?;
        if self.model.trim().is_empty() {
            return Err(ElevenLabsTtsBuildError::EmptyModel);
        }
        let mut seen = HashSet::new();
        for voice in &self.voices {
            if !is_valid_voice_id(&voice.id) || !seen.insert(voice.id.as_str()) {
                return Err(ElevenLabsTtsBuildError::InvalidVoiceId(voice.id.clone()));
            }
            if !is_valid_label(&voice.label) {
                return Err(ElevenLabsTtsBuildError::InvalidLabel(voice.id.clone()));
            }
        }
        Ok(())
    }
}

/// `elevenlabs.` plus letters and digits, at most 40 characters in all: the
/// remote id ends up in a URL path, so nothing else may pass.
pub(crate) fn is_valid_voice_id(id: &str) -> bool {
    id.strip_prefix(VOICE_PREFIX)
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric()))
        && id.chars().count() <= 40
}

pub(crate) fn is_valid_label(label: &str) -> bool {
    (1..=40).contains(&label.chars().count())
}

#[derive(Debug, thiserror::Error)]
pub enum ElevenLabsTtsBuildError {
    #[error("the ElevenLabs URL is not a valid http(s) URL")]
    InvalidUrl,
    #[error("the ElevenLabs model name is empty")]
    EmptyModel,
    #[error("the ElevenLabs API key is not a valid header value")]
    InvalidKey,
    #[error("voice id `{0}` is not `elevenlabs.` plus letters and digits, or is listed twice")]
    InvalidVoiceId(String),
    #[error("the label of voice `{0}` must be 1-40 characters")]
    InvalidLabel(String),
    #[error("cannot build the HTTP client: {0}")]
    Client(String),
}

/// Only these models take `language_code` (ISO 639-1); `multilingual_v2`
/// ignores or refuses it, so it is never sent there.
fn accepts_language_code(model: &str) -> bool {
    matches!(
        model,
        "eleven_flash_v2_5" | "eleven_turbo_v2_5" | "eleven_v3"
    )
}

pub struct ElevenLabsSynthesizer {
    http: reqwest::Client,
    /// `{base}/v1/text-to-speech/`; the voice id is appended.
    url: String,
    models_url: String,
    info: EngineInfo,
    model: String,
    /// Replaced as a whole by `set_voices`; a reader clones the `Arc`.
    voices: RwLock<Arc<[Voice]>>,
    /// The preferred default, honoured while it is in the list.
    preferred_default: String,
    seed: u32,
    settings: VoiceSettings,
}

impl ElevenLabsSynthesizer {
    pub fn new(config: ElevenLabsTtsConfig) -> Result<Self, ElevenLabsTtsBuildError> {
        config.validate()?;
        let root = root_url(&config.base_url).ok_or(ElevenLabsTtsBuildError::InvalidUrl)?;
        let http = client(
            &config.api_key,
            config.connect_timeout,
            config.request_timeout,
        )
        .map_err(|e| match e {
            ClientError::InvalidKey => ElevenLabsTtsBuildError::InvalidKey,
            ClientError::Build(m) => ElevenLabsTtsBuildError::Client(m),
        })?;
        let s = config.voice_settings;
        // Everything that changes the audio, so a change makes new cache keys.
        let params = format!(
            "format={OUTPUT_FORMAT};seed={};stability={};similarity={};style={};speed={};boost={};language_code={};encoded=ogg-opus-mono-{}k",
            config.seed,
            s.stability,
            s.similarity_boost,
            s.style,
            s.speed,
            s.use_speaker_boost,
            if accepts_language_code(&config.model) {
                "per-request"
            } else {
                "none"
            },
            BITRATE / 1000
        );
        Ok(Self {
            http,
            url: format!("{root}/v1/text-to-speech/"),
            models_url: format!("{root}/v1/models"),
            info: EngineInfo {
                engine: ENGINE.to_owned(),
                model: config.model.clone(),
                params,
            },
            model: config.model,
            voices: RwLock::new(config.voices.into()),
            preferred_default: config.default_voice,
            seed: config.seed,
            settings: s,
        })
    }
}

/// Connect errors and timeouts mean the engine cannot be used now, which is
/// not the text's fault: the caller may fall back or retry.
fn transport(e: &reqwest::Error) -> SpeechError {
    let kind = if e.is_timeout() {
        "timeout"
    } else if e.is_connect() {
        "connect"
    } else {
        "transport"
    };
    tracing::warn!(tts.engine = ENGINE, tts.failure = kind, "tts call failed");
    SpeechError::Unavailable(kind.to_owned())
}

impl ElevenLabsSynthesizer {
    // Only sizes are traced: the text must not reach a log.
    #[tracing::instrument(name = "tts.synthesize", skip_all, fields(tts.engine = ENGINE, tts.chars = text.chars().count()))]
    async fn speak(
        &self,
        text: &str,
        voice: &str,
        language: ContentLanguage,
    ) -> Result<SynthesizedClip, SpeechError> {
        let voices = self.voices();
        let remote = voices
            .iter()
            .find(|v| v.id == voice)
            .and_then(|v| v.id.strip_prefix(VOICE_PREFIX))
            .ok_or(SpeechError::UnknownVoice)?;
        let mut body = json!({
            "text": text,
            "model_id": self.model,
            "seed": self.seed,
            "voice_settings": {
                "stability": self.settings.stability,
                "similarity_boost": self.settings.similarity_boost,
                "style": self.settings.style,
                "speed": self.settings.speed,
                "use_speaker_boost": self.settings.use_speaker_boost,
            },
        });
        if accepts_language_code(&self.model) {
            body["language_code"] = json!(language.code());
        }
        let response = self
            .http
            .post(format!(
                "{}{remote}?output_format={OUTPUT_FORMAT}",
                self.url
            ))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send()
            .await
            .map_err(|e| transport(&e))?;
        let status = response.status();
        // The body of an error is not echoed: it is the engine's, not ours to log.
        if !status.is_success() {
            tracing::warn!(
                tts.engine = ENGINE,
                tts.status = status.as_u16(),
                "tts call refused"
            );
            let message = format!("HTTP {status}");
            // 402 is the plan refusing this voice (Voice Library voices on a
            // free plan): only that voice is removed, the block falls back.
            // 401 (bad key) and 429/5xx hit the whole account: every block
            // would fail, so the worker must fall back at once.
            return Err(if status.as_u16() == 402 {
                SpeechError::VoiceNotAllowed(message)
            } else if matches!(status.as_u16(), 401 | 429) || status.is_server_error() {
                SpeechError::Unavailable(message)
            } else {
                SpeechError::Failed(message)
            });
        }
        let bytes = response.bytes().await.map_err(|e| transport(&e))?;
        if bytes.len() % 2 != 0 {
            return Err(SpeechError::Failed("the audio is not 16-bit PCM".into()));
        }
        // Encoding is CPU work: keep it off the async threads.
        let encoded = tokio::task::spawn_blocking(move || {
            let pcm: Vec<i16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| i16::from_le_bytes(*b))
                .collect();
            encode_ogg_opus(&pcm).map_err(|e| e.to_string())
        })
        .await
        .map_err(|e| SpeechError::Failed(e.to_string()))?
        .map_err(SpeechError::Failed)?;
        Ok(SynthesizedClip {
            audio: encoded.audio,
            duration_ms: encoded.duration_ms,
        })
    }
}

#[async_trait]
impl SpeechSynthesizer for ElevenLabsSynthesizer {
    fn engine(&self) -> &EngineInfo {
        &self.info
    }

    fn voices(&self) -> Arc<[Voice]> {
        self.voices
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn default_voice(&self) -> String {
        let voices = self.voices();
        voices
            .iter()
            .find(|v| v.id == self.preferred_default)
            .or_else(|| voices.first())
            .map_or_else(String::new, |v| v.id.clone())
    }

    /// Voices with an id or label the adapter would not take (the remote id
    /// ends up in a URL path) and repeated ids are dropped.
    fn set_voices(&self, voices: Vec<Voice>) {
        let mut seen = HashSet::new();
        let kept: Arc<[Voice]> = voices
            .into_iter()
            .filter(|v| {
                is_valid_voice_id(&v.id) && is_valid_label(&v.label) && seen.insert(v.id.clone())
            })
            .collect();
        *self.voices.write().unwrap_or_else(PoisonError::into_inner) = kept;
    }

    fn remove_voice(&self, voice: &str) {
        let mut guard = self.voices.write().unwrap_or_else(PoisonError::into_inner);
        let kept: Arc<[Voice]> = guard.iter().filter(|v| v.id != voice).cloned().collect();
        *guard = kept;
    }

    async fn is_up(&self) -> bool {
        self.http
            .get(&self.models_url)
            .timeout(Duration::from_secs(2))
            .send()
            .await
            .is_ok_and(|r| r.status().is_success())
    }

    async fn synthesize_stream(
        &self,
        text: Box<dyn Chunks<String>>,
        voice: &str,
        language: ContentLanguage,
    ) -> Result<SpeechStream, SpeechError> {
        let text = join_text(text).await;
        Ok(OneChunk::boxed(Ok(self
            .speak(&text, voice, language)
            .await?)))
    }
}

const _: () = assert!(
    SAMPLE_RATE == 24_000,
    "OUTPUT_FORMAT must match the encoder"
);
