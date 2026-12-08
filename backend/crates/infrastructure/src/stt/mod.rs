//! Speech-to-text adapters (ADR 0023): any engine that speaks the
//! OpenAI-compatible transcription API (local, no audio leaves the server),
//! and `ElevenLabs` Scribe (external).

mod elevenlabs;
mod openai;

pub use elevenlabs::{ElevenLabsSttBuildError, ElevenLabsSttConfig, ElevenLabsTranscriber};

pub use openai::{OpenAiSttBuildError, OpenAiSttConfig, OpenAiSttTranscriber};
