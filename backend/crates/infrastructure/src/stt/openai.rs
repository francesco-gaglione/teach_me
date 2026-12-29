//! `SpeechTranscriber` over the OpenAI-compatible transcription API
//! (`POST {url}/v1/audio/transcriptions`, multipart), as served by speaches /
//! faster-whisper, whisper.cpp's server or `LocalAI`. The probe is `GET {url}/health`.

use std::time::Duration;

use async_trait::async_trait;
use domain::{AudioStream, OneChunk, TranscriptEvent, TranscriptStream};
use domain::{SpeechTranscriber, TranscribeError, Transcription};
use reqwest::multipart::{Form, Part};
use serde::Deserialize;

#[derive(Debug, Clone)]
pub struct OpenAiSttConfig {
    /// Base URL of the engine, without `/v1/audio/transcriptions`.
    pub base_url: String,
    /// Model name sent with every request.
    pub model: String,
    pub connect_timeout: Duration,
    /// Whole request. 120 s of audio on a CPU takes tens of seconds with a
    /// small model and requests wait their turn there: be generous, but stay
    /// below the route timeout of the API.
    pub request_timeout: Duration,
}

impl OpenAiSttConfig {
    /// Multilingual, int8 on CPU; see `deploy/docker-compose.yml`.
    pub const DEFAULT_MODEL: &'static str = "Systran/faster-whisper-small";

    #[must_use]
    pub fn new(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            model: Self::DEFAULT_MODEL.to_owned(),
            connect_timeout: Duration::from_secs(10),
            request_timeout: Duration::from_secs(180),
        }
    }

    /// Checks the URL and the model, so a mistake stops the start instead of
    /// failing the first dictation.
    pub fn validate(&self) -> Result<(), OpenAiSttBuildError> {
        base_url(&self.base_url)?;
        if self.model.trim().is_empty() {
            return Err(OpenAiSttBuildError::EmptyModel);
        }
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum OpenAiSttBuildError {
    #[error("the STT URL is not a valid http(s) URL")]
    InvalidUrl,
    #[error("the STT model name is empty")]
    EmptyModel,
    #[error("cannot build the HTTP client: {0}")]
    Client(String),
}

fn base_url(raw: &str) -> Result<url::Url, OpenAiSttBuildError> {
    url::Url::parse(raw)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some())
        .ok_or(OpenAiSttBuildError::InvalidUrl)
}

pub struct OpenAiSttTranscriber {
    http: reqwest::Client,
    url: String,
    health_url: String,
    model: String,
}

impl OpenAiSttTranscriber {
    pub fn new(config: OpenAiSttConfig) -> Result<Self, OpenAiSttBuildError> {
        config.validate()?;
        let base = base_url(&config.base_url)?;
        let root = base.as_str().trim_end_matches('/').to_owned();
        let http = reqwest::Client::builder()
            .connect_timeout(config.connect_timeout)
            .timeout(config.request_timeout)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| OpenAiSttBuildError::Client(e.without_url().to_string()))?;
        Ok(Self {
            http,
            url: format!("{root}/v1/audio/transcriptions"),
            health_url: format!("{root}/health"),
            model: config.model,
        })
    }
}

/// The fields of `verbose_json` (and of `json`, which lacks `language`) that
/// matter; the rest is ignored.
#[derive(Deserialize)]
struct Reply {
    text: String,
    language: Option<String>,
}

fn transport(e: reqwest::Error) -> TranscribeError {
    TranscribeError::Unavailable(e.without_url().to_string())
}

/// Engines answer a code (`it`) or, like `OpenAI`, a name (`italian`): only a
/// code is passed on, anything else is "not reported".
fn language_code(raw: Option<String>) -> Option<String> {
    raw.map(|l| l.trim().to_ascii_lowercase())
        .filter(|l| l.len() == 2 && l.bytes().all(|b| b.is_ascii_lowercase()))
}

impl OpenAiSttTranscriber {
    // Only sizes are traced: neither the audio nor the text may reach a log.
    #[tracing::instrument(name = "stt.transcribe", skip_all, fields(stt.bytes = wav.len()))]
    async fn hear(
        &self,
        wav: &[u8],
        language: Option<&str>,
    ) -> Result<Transcription, TranscribeError> {
        let file = Part::bytes(wav.to_vec())
            .file_name("audio.wav")
            .mime_str("audio/wav")
            .map_err(|e| TranscribeError::Failed(e.to_string()))?;
        let mut form = Form::new()
            .part("file", file)
            .text("model", self.model.clone())
            // Carries the detected language, which `json` does not.
            .text("response_format", "verbose_json");
        if let Some(language) = language {
            form = form.text("language", language.to_owned());
        }
        let response = self
            .http
            .post(&self.url)
            .multipart(form)
            .send()
            .await
            .map_err(transport)?;
        let status = response.status();
        // The body of an error is not echoed: it is the engine's, not ours to log.
        if !status.is_success() {
            return Err(if matches!(status.as_u16(), 502..=504) {
                TranscribeError::Unavailable(format!("HTTP {status}"))
            } else {
                TranscribeError::Failed(format!("HTTP {status}"))
            });
        }
        let bytes = response.bytes().await.map_err(transport)?;
        let reply: Reply = serde_json::from_slice(&bytes)
            .map_err(|_| TranscribeError::Failed("the answer is not the expected JSON".into()))?;
        Ok(Transcription {
            text: reply.text.trim().to_owned(),
            language: language_code(reply.language),
        })
    }
}

#[async_trait]
impl SpeechTranscriber for OpenAiSttTranscriber {
    async fn is_up(&self) -> bool {
        self.http
            .get(&self.health_url)
            .timeout(Duration::from_secs(2))
            .send()
            .await
            .is_ok_and(|r| r.status().is_success())
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_configuration_is_checked() {
        assert!(OpenAiSttTranscriber::new(OpenAiSttConfig::new("http://stt:8000")).is_ok());
        assert!(matches!(
            OpenAiSttTranscriber::new(OpenAiSttConfig::new("ftp://x")),
            Err(OpenAiSttBuildError::InvalidUrl)
        ));
        let mut c = OpenAiSttConfig::new("http://stt:8000");
        c.model = "  ".into();
        assert!(matches!(c.validate(), Err(OpenAiSttBuildError::EmptyModel)));
    }

    #[test]
    fn only_a_language_code_is_passed_on() {
        assert_eq!(language_code(Some("it".into())).as_deref(), Some("it"));
        assert_eq!(language_code(Some("IT".into())).as_deref(), Some("it"));
        assert_eq!(language_code(Some("italian".into())), None);
        assert_eq!(language_code(Some(String::new())), None);
        assert_eq!(language_code(None), None);
    }
}
