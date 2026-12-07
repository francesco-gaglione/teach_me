//! Port of the dictation feature (ADR 0023): the speech-to-text engine.

use async_trait::async_trait;

use crate::stt::{TranscribeError, Transcription};

/// A speech-to-text engine. Any engine with an OpenAI-compatible transcription
/// API (or another protocol, behind another adapter) can sit behind it.
#[async_trait]
pub trait SpeechTranscriber: Send + Sync {
    /// Whether the engine answers right now (a cheap probe, for readiness).
    /// Adapters without a way to ask assume it does.
    async fn is_up(&self) -> bool {
        true
    }
    /// Transcribes a WAV file. `language` is an ISO 639-1 code; `None` lets the
    /// engine detect it. Must not keep `wav` nor log what it hears.
    async fn transcribe(
        &self,
        wav: &[u8],
        language: Option<&str>,
    ) -> Result<Transcription, TranscribeError>;
}
