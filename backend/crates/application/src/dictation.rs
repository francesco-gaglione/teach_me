//! Dictation use cases (ADR 0023, contract `stt.md`): is the feature on, and
//! turn a recording into text. Nothing is stored: the audio goes to the engine
//! and the text back to the caller.

use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;

use domain::{MAX_DICTATION_SECONDS, SpeechTranscriber, SttEngineId, TranscribeError};

/// The engines that are configured; each is optional.
#[derive(Clone, Default)]
pub struct SttEngines {
    pub local: Option<Arc<dyn SpeechTranscriber>>,
    pub elevenlabs: Option<Arc<dyn SpeechTranscriber>>,
}

impl SttEngines {
    #[must_use]
    pub fn get(&self, id: SttEngineId) -> Option<&Arc<dyn SpeechTranscriber>> {
        match id {
            SttEngineId::Local => self.local.as_ref(),
            SttEngineId::ElevenLabs => self.elevenlabs.as_ref(),
        }
    }

    /// The configured engines, local first.
    #[must_use]
    pub fn configured(&self) -> Vec<(SttEngineId, Arc<dyn SpeechTranscriber>)> {
        SttEngineId::ALL
            .into_iter()
            .filter_map(|id| self.get(id).map(|e| (id, e.clone())))
            .collect()
    }

    /// The engine used when the request names none: `preferred` if it is
    /// configured, else the other configured one, else none (`stt.md` §2.1).
    #[must_use]
    pub fn default_engine(&self, preferred: SttEngineId) -> Option<SttEngineId> {
        if self.get(preferred).is_some() {
            return Some(preferred);
        }
        SttEngineId::ALL
            .into_iter()
            .find(|id| self.get(*id).is_some())
    }
}

/// Total time of an `elevenlabs` request that falls back to the local engine,
/// below the 150 s clients allow (`stt.md` §3.1). `engine=local` has no such
/// budget: its own adapter timeout applies.
const FALLBACK_BUDGET: Duration = Duration::from_secs(140);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictationAvailability {
    pub available: bool,
    pub max_seconds: u32,
    pub engines: Vec<SttEngineId>,
    pub default_engine: Option<SttEngineId>,
}

/// What the endpoint answers: the transcript, the language it is in and the
/// engine that produced it (not always the one asked for: see the fallback).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dictated {
    pub text: String,
    pub language: Option<String>,
    pub engine: SttEngineId,
}

#[derive(Debug, thiserror::Error)]
pub enum DictationError {
    /// No engine is configured.
    #[error("dictation is off")]
    Off,
    #[error("the body is empty or not a WAV file")]
    InvalidAudio,
    #[error("the language is not an ISO 639-1 code")]
    InvalidLanguage,
    /// The engine is unknown or not configured.
    #[error("the engine is not one of the configured engines")]
    InvalidEngine,
    #[error(transparent)]
    Engine(#[from] TranscribeError),
}

pub struct DictationService {
    engines: SttEngines,
    default_engine: Option<SttEngineId>,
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
    /// `preferred` is `TEACH_ME_STT_PROVIDER`; when it names an engine that is
    /// not configured the other one becomes the default.
    #[must_use]
    pub fn new(engines: SttEngines, preferred: SttEngineId) -> Self {
        let default_engine = engines.default_engine(preferred);
        Self {
            engines,
            default_engine,
        }
    }

    #[must_use]
    pub fn availability(&self) -> DictationAvailability {
        let engines: Vec<_> = self
            .engines
            .configured()
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        DictationAvailability {
            available: !engines.is_empty(),
            max_seconds: MAX_DICTATION_SECONDS,
            engines,
            default_engine: self.default_engine,
        }
    }

    /// The feature being off is reported first, so a client that ignored
    /// `available` learns that there is nothing to fix in its request. Then the
    /// language, the engine and the audio, in that order.
    ///
    /// Fallback is one-directional (ADR 0024): `ElevenLabs` may fall back to the
    /// local engine, never the other way round, so audio only goes out when the
    /// user (or the server default) chose it.
    pub async fn transcribe(
        &self,
        wav: &[u8],
        language: Option<&str>,
        engine: Option<&str>,
    ) -> Result<Dictated, DictationError> {
        let default = self.default_engine.ok_or(DictationError::Off)?;
        if let Some(code) = language
            && !is_language_code(code)
        {
            return Err(DictationError::InvalidLanguage);
        }
        let wanted = match engine {
            None => default,
            Some(id) => SttEngineId::parse(id)
                .filter(|id| self.engines.get(*id).is_some())
                .ok_or(DictationError::InvalidEngine)?,
        };
        if !is_wav(wav) {
            return Err(DictationError::InvalidAudio);
        }
        let (used, heard) = self.run(wanted, wav, language).await?;
        Ok(Dictated {
            text: heard.text,
            // The caller's choice wins over what the engine guessed.
            language: language.map(str::to_owned).or(heard.language),
            engine: used,
        })
    }

    async fn run(
        &self,
        wanted: SttEngineId,
        wav: &[u8],
        language: Option<&str>,
    ) -> Result<(SttEngineId, domain::Transcription), TranscribeError> {
        // `wanted` is configured: checked by the caller.
        let Some(engine) = self.engines.get(wanted) else {
            return Err(TranscribeError::Unavailable("engine not configured".into()));
        };
        let started = Instant::now();
        match engine.transcribe(wav, language).await {
            Ok(heard) => Ok((wanted, heard)),
            Err(e) => match (wanted, &self.engines.local) {
                (SttEngineId::ElevenLabs, Some(local)) => {
                    // Failure kind or status only: never the key nor the transcript.
                    tracing::warn!(error = %e, "ElevenLabs transcription failed, falling back to the local engine");
                    // The client waits 150 s: ElevenLabs (up to 45 s) plus a slow
                    // local engine (up to 180 s) must not exceed it, so the whole
                    // path gets one budget and the fallback runs in what is left.
                    let left = FALLBACK_BUDGET.saturating_sub(started.elapsed());
                    let heard = tokio::time::timeout(left, local.transcribe(wav, language))
                        .await
                        .map_err(|_| {
                            TranscribeError::Unavailable("the fallback ran out of time".into())
                        })??;
                    Ok((SttEngineId::Local, heard))
                }
                _ => Err(e),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use domain::Transcription;
    use domain::{AudioStream, OneChunk, TranscriptEvent, TranscriptStream};

    use super::*;

    struct Fake {
        heard: Result<Transcription, String>,
        calls: Mutex<usize>,
    }

    impl Fake {
        fn hear(&self, _: &[u8], _: Option<&str>) -> Result<Transcription, TranscribeError> {
            *self.calls.lock().unwrap() += 1;
            self.heard.clone().map_err(TranscribeError::Unavailable)
        }
    }

    #[async_trait]
    impl SpeechTranscriber for Fake {
        async fn transcribe_stream(
            &self,
            audio: AudioStream,
            language: Option<&str>,
        ) -> Result<TranscriptStream, TranscribeError> {
            let wav = audio.into_wav().await;
            Ok(OneChunk::boxed(Ok(TranscriptEvent::Final(
                self.hear(&wav, language)?,
            ))))
        }
    }

    fn fake(heard: Result<Transcription, String>) -> Arc<Fake> {
        Arc::new(Fake {
            heard,
            calls: Mutex::new(0),
        })
    }

    fn calls(f: &Fake) -> usize {
        *f.calls.lock().unwrap()
    }

    fn service(heard: Result<Transcription, String>) -> DictationService {
        DictationService::new(
            SttEngines {
                local: Some(fake(heard)),
                elevenlabs: None,
            },
            SttEngineId::Local,
        )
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
        let off = DictationService::new(SttEngines::default(), SttEngineId::Local);
        let a = off.availability();
        assert!(!a.available);
        assert_eq!(a.max_seconds, 120);
        assert_eq!(a.engines, Vec::<SttEngineId>::new());
        assert_eq!(a.default_engine, None);
        assert!(matches!(
            off.transcribe(WAV, None, None).await,
            Err(DictationError::Off)
        ));
    }

    #[tokio::test]
    async fn the_requested_language_wins_over_the_detected_one() {
        let s = service(Ok(heard("ciao", Some("en"))));
        let d = s.transcribe(WAV, Some("it"), None).await.unwrap();
        assert_eq!(d.language.as_deref(), Some("it"));
        let d = s.transcribe(WAV, None, None).await.unwrap();
        assert_eq!(d.language.as_deref(), Some("en"));
        assert_eq!(d.engine, SttEngineId::Local);
        let s = service(Ok(heard("", None)));
        assert_eq!(s.transcribe(WAV, None, None).await.unwrap().language, None);
    }

    #[tokio::test]
    async fn bad_input_never_reaches_the_engine() {
        let s = service(Err("must not be called".into()));
        for bad in [&b""[..], b"RIFF", b"ID3\x04 not a wav at all"] {
            assert!(matches!(
                s.transcribe(bad, None, None).await,
                Err(DictationError::InvalidAudio)
            ));
        }
        for bad in ["IT", "ita", "i", "1t", ""] {
            assert!(matches!(
                s.transcribe(WAV, Some(bad), None).await,
                Err(DictationError::InvalidLanguage)
            ));
        }
        assert!(matches!(
            s.transcribe(WAV, None, None).await,
            Err(DictationError::Engine(TranscribeError::Unavailable(_)))
        ));
    }

    #[test]
    fn the_default_is_the_provider_or_the_other_configured_engine() {
        let both = SttEngines {
            local: Some(fake(Err("x".into()))),
            elevenlabs: Some(fake(Err("x".into()))),
        };
        assert_eq!(
            both.default_engine(SttEngineId::ElevenLabs),
            Some(SttEngineId::ElevenLabs)
        );
        assert_eq!(
            both.default_engine(SttEngineId::Local),
            Some(SttEngineId::Local)
        );
        let only_local = SttEngines {
            local: both.local.clone(),
            elevenlabs: None,
        };
        assert_eq!(
            only_local.default_engine(SttEngineId::ElevenLabs),
            Some(SttEngineId::Local)
        );
        let only_el = SttEngines {
            local: None,
            elevenlabs: both.elevenlabs.clone(),
        };
        assert_eq!(
            only_el.default_engine(SttEngineId::Local),
            Some(SttEngineId::ElevenLabs)
        );
    }

    #[tokio::test]
    async fn elevenlabs_falls_back_to_local_but_never_the_reverse() {
        let local = fake(Ok(heard("locale", None)));
        let el = fake(Err("HTTP 429".into()));
        let s = DictationService::new(
            SttEngines {
                local: Some(local.clone()),
                elevenlabs: Some(el.clone()),
            },
            SttEngineId::ElevenLabs,
        );
        let d = s.transcribe(WAV, None, None).await.unwrap();
        assert_eq!((d.text.as_str(), d.engine), ("locale", SttEngineId::Local));
        assert_eq!((calls(&el), calls(&local)), (1, 1));

        let local = fake(Err("down".into()));
        let el = fake(Ok(heard("x", None)));
        let s = DictationService::new(
            SttEngines {
                local: Some(local.clone()),
                elevenlabs: Some(el.clone()),
            },
            SttEngineId::ElevenLabs,
        );
        assert!(s.transcribe(WAV, None, Some("local")).await.is_err());
        assert_eq!(calls(&el), 0);
    }

    struct Slow(Duration);

    impl Slow {
        async fn hear(&self, _: &[u8], _: Option<&str>) -> Result<Transcription, TranscribeError> {
            tokio::time::sleep(self.0).await;
            Ok(Transcription {
                text: "late".into(),
                language: None,
            })
        }
    }

    #[async_trait]
    impl SpeechTranscriber for Slow {
        async fn transcribe_stream(
            &self,
            audio: AudioStream,
            language: Option<&str>,
        ) -> Result<TranscriptStream, TranscribeError> {
            let wav = audio.into_wav().await;
            Ok(OneChunk::boxed(Ok(TranscriptEvent::Final(
                self.hear(&wav, language).await?,
            ))))
        }
    }

    struct SlowFail(Duration);

    impl SlowFail {
        async fn hear(&self, _: &[u8], _: Option<&str>) -> Result<Transcription, TranscribeError> {
            tokio::time::sleep(self.0).await;
            Err(TranscribeError::Unavailable("HTTP 503".into()))
        }
    }

    #[async_trait]
    impl SpeechTranscriber for SlowFail {
        async fn transcribe_stream(
            &self,
            audio: AudioStream,
            language: Option<&str>,
        ) -> Result<TranscriptStream, TranscribeError> {
            let wav = audio.into_wav().await;
            Ok(OneChunk::boxed(Ok(TranscriptEvent::Final(
                self.hear(&wav, language).await?,
            ))))
        }
    }

    fn slow_pair(el: Arc<dyn SpeechTranscriber>, local: Duration) -> DictationService {
        DictationService::new(
            SttEngines {
                local: Some(Arc::new(Slow(local))),
                elevenlabs: Some(el),
            },
            SttEngineId::ElevenLabs,
        )
    }

    #[tokio::test(start_paused = true)]
    async fn the_fallback_runs_in_what_is_left_of_the_budget() {
        let el = || Arc::new(SlowFail(Duration::from_secs(45)));
        // A local engine that would take 180 s is cut at 140 s in total.
        let s = slow_pair(el(), Duration::from_secs(180));
        let t = Instant::now();
        let r = s.transcribe(WAV, None, None).await;
        assert!(matches!(
            r,
            Err(DictationError::Engine(TranscribeError::Unavailable(_)))
        ));
        assert_eq!(t.elapsed(), Duration::from_secs(140));

        // One that fits in the remaining 95 s answers.
        let s = slow_pair(el(), Duration::from_secs(90));
        let d = s.transcribe(WAV, None, None).await.unwrap();
        assert_eq!(d.engine, SttEngineId::Local);

        // engine=local keeps its own behaviour: no new budget.
        let s = slow_pair(el(), Duration::from_secs(170));
        let t = Instant::now();
        let d = s.transcribe(WAV, None, Some("local")).await.unwrap();
        assert_eq!(d.engine, SttEngineId::Local);
        assert_eq!(t.elapsed(), Duration::from_secs(170));
    }

    #[tokio::test]
    async fn an_unknown_or_unconfigured_engine_is_invalid() {
        let s = service(Ok(heard("x", None)));
        for bad in ["elevenlabs", "Local", "whisper", ""] {
            assert!(matches!(
                s.transcribe(WAV, None, Some(bad)).await,
                Err(DictationError::InvalidEngine)
            ));
        }
    }
}
