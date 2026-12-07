//! Speech-to-text adapters (ADR 0023): today one, any engine that speaks the
//! OpenAI-compatible transcription API.

mod openai;

pub use openai::{OpenAiSttBuildError, OpenAiSttConfig, OpenAiSttTranscriber};
