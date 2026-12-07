//! Dictation use cases (ADR 0023, contract `stt.md`): is the feature on, and
//! turn a recording into text. Nothing is stored: the audio goes to the engine
//! and the text back to the caller.

use std::sync::Arc;

use domain::{MAX_DICTATION_SECONDS, SpeechTranscriber, TranscribeError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DictationAvailability {
    pub available: bool,
    pub max_seconds: u32,
}

/// What the endpoint answers: the transcript and the language it is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dictated {
    pub text: String,
    pub language: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum DictationError {
    /// No engine is configured (`TEACH_ME_STT_URL` unset).
    #[error("dictation is off")]
    Off,
    #[error("the body is empty or not a WAV file")]
    InvalidAudio,
    #[error("the language is not an ISO 639-1 code")]
    InvalidLanguage,
    #[error(transparent)]
    Engine(#[from] TranscribeError),
}

pub struct DictationService {
    transcriber: Option<Arc<dyn SpeechTranscriber>>,
}

/// Two lowercase ASCII letters (ISO 639-1).
#[must_use]
pub fn is_language_code(code: &str) -> bool {
    code.len() == 2 && code.bytes().all(|b| b.is_ascii_lowercase())
}

/// A RIFF container of type WAVE. The engine decides whether it can decode the
/// rest; only the cheap, certain mistakes (empty body, other formats) stop here.
fn is_wav(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE"
}

impl DictationService {
    #[must_use]
    pub fn new(transcriber: Option<Arc<dyn SpeechTranscriber>>) -> Self {
        Self { transcriber }
    }

    #[must_use]
    pub fn availability(&self) -> DictationAvailability {
        DictationAvailability {
            available: self.transcriber.is_some(),
            max_seconds: MAX_DICTATION_SECONDS,
        }
    }

    /// The feature being off is reported first, so a client that ignored
    /// `available` learns that there is nothing to fix in its request.
    pub async fn transcribe(
        &self,
        wav: &[u8],
        language: Option<&str>,
    ) -> Result<Dictated, DictationError> {
        let engine = self.transcriber.as_ref().ok_or(DictationError::Off)?;
        if let Some(code) = language
            && !is_language_code(code)
        {
            return Err(DictationError::InvalidLanguage);
        }
        if !is_wav(wav) {
            return Err(DictationError::InvalidAudio);
        }
        let heard = engine.transcribe(wav, language).await?;
        Ok(Dictated {
            text: heard.text,
            // The caller's choice wins over what the engine guessed.
            language: language.map(str::to_owned).or(heard.language),
        })
    }
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;
    use domain::Transcription;

    use super::*;

    struct Fake(Result<Transcription, String>);

    #[async_trait]
    impl SpeechTranscriber for Fake {
        async fn transcribe(
            &self,
            _: &[u8],
            _: Option<&str>,
        ) -> Result<Transcription, TranscribeError> {
            self.0.clone().map_err(TranscribeError::Unavailable)
        }
    }

    fn service(heard: Result<Transcription, String>) -> DictationService {
        DictationService::new(Some(Arc::new(Fake(heard))))
    }

    fn heard(text: &str, language: Option<&str>) -> Transcription {
        Transcription {
            text: text.into(),
            language: language.map(str::to_owned),
        }
    }

    const WAV: &[u8] = b"RIFF\x24\0\0\0WAVEfmt ";

    #[tokio::test]
    async fn off_without_an_engine() {
        let off = DictationService::new(None);
        assert!(!off.availability().available);
        assert_eq!(off.availability().max_seconds, 120);
        assert!(matches!(
            off.transcribe(WAV, None).await,
            Err(DictationError::Off)
        ));
    }

    #[tokio::test]
    async fn the_requested_language_wins_over_the_detected_one() {
        let s = service(Ok(heard("ciao", Some("en"))));
        let d = s.transcribe(WAV, Some("it")).await.unwrap();
        assert_eq!(d.language.as_deref(), Some("it"));
        let d = s.transcribe(WAV, None).await.unwrap();
        assert_eq!(d.language.as_deref(), Some("en"));
        let s = service(Ok(heard("", None)));
        assert_eq!(s.transcribe(WAV, None).await.unwrap().language, None);
    }

    #[tokio::test]
    async fn bad_input_never_reaches_the_engine() {
        let s = service(Err("must not be called".into()));
        for bad in [&b""[..], b"RIFF", b"ID3\x04 not a wav at all"] {
            assert!(matches!(
                s.transcribe(bad, None).await,
                Err(DictationError::InvalidAudio)
            ));
        }
        for bad in ["IT", "ita", "i", "1t", ""] {
            assert!(matches!(
                s.transcribe(WAV, Some(bad)).await,
                Err(DictationError::InvalidLanguage)
            ));
        }
        assert!(matches!(
            s.transcribe(WAV, None).await,
            Err(DictationError::Engine(TranscribeError::Unavailable(_)))
        ));
    }
}
