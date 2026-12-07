//! Speech-to-text dictation (ADR 0023): what the engine port speaks about.
//! Audio is passed through and never kept; transcripts are never logged.

/// Longest recording the app may send, in seconds (`stt.md` §2.1).
pub const MAX_DICTATION_SECONDS: u32 = 120;

/// What an engine heard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transcription {
    /// Empty when no speech was found.
    pub text: String,
    /// ISO 639-1 code the engine detected, when it reports one.
    pub language: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum TranscribeError {
    /// The engine could not be reached or timed out.
    #[error("speech-to-text engine unavailable: {0}")]
    Unavailable(String),
    /// The engine answered with an error or with something unusable.
    #[error("speech-to-text failed: {0}")]
    Failed(String),
}
