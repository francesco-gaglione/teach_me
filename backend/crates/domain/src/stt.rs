//! Speech-to-text dictation (ADR 0023): what the engine port speaks about.
//! Audio is passed through and never kept; transcripts are never logged.

/// Longest recording the app may send, in seconds (`stt.md` §2.1).
pub const MAX_DICTATION_SECONDS: u32 = 120;

/// The engines the user can choose between (`stt.md` §1). The port is the same
/// for both; this names which one a request wants and which one answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SttEngineId {
    Local,
    ElevenLabs,
}

impl SttEngineId {
    /// Fixed order of `GET /stt`: local, then `ElevenLabs`.
    pub const ALL: [Self; 2] = [Self::Local, Self::ElevenLabs];

    /// The value of the `engine` query parameter and of `engines[].id`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::ElevenLabs => "elevenlabs",
        }
    }

    /// Whether the audio leaves the home server with this engine.
    #[must_use]
    pub fn is_external(self) -> bool {
        matches!(self, Self::ElevenLabs)
    }

    /// Parses an id; `None` for anything else (ids are case-sensitive).
    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.as_str() == id)
    }
}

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
