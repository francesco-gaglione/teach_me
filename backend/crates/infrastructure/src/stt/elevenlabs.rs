//! `SpeechTranscriber` over `ElevenLabs` Scribe (`POST {base}/v1/speech-to-text`,
//! multipart). Audio leaves the home server here, so the adapter keeps nothing
//! and logs only the kind of a failure. `enable_logging` is never sent: zero
//! retention is Enterprise-only and the owner accepted the default retention.
//! The probe is `GET {base}/v1/models`.

use std::time::Duration;

use async_trait::async_trait;
use domain::{Secret, SpeechTranscriber, TranscribeError, Transcription};
use reqwest::multipart::{Form, Part};
use serde::Deserialize;

const KEY_HEADER: &str = "xi-api-key";

#[derive(Debug, Clone)]
pub struct ElevenLabsSttConfig {
    /// Base URL, without `/v1/...` (regional hosts, a fake server in tests).
    pub base_url: String,
    /// Sent only in the `xi-api-key` header; `Debug` redacts it.
    pub api_key: Secret,
    pub model: String,
    pub connect_timeout: Duration,
    /// Short on purpose: a hung call is followed by the local fallback, and
    /// `DictationService` caps the whole path at 140 s (the client waits 150 s).
    pub request_timeout: Duration,
}

impl ElevenLabsSttConfig {
    pub const DEFAULT_BASE_URL: &'static str = "https://api.elevenlabs.io";
    pub const DEFAULT_MODEL: &'static str = "scribe_v3";

    #[must_use]
    pub fn new(api_key: Secret) -> Self {
        Self {
            base_url: Self::DEFAULT_BASE_URL.to_owned(),
            api_key,
            model: Self::DEFAULT_MODEL.to_owned(),
            connect_timeout: Duration::from_secs(5),
            request_timeout: Duration::from_secs(45),
        }
    }

    /// Checks the URL and the model, so a mistake stops the start instead of
    /// failing the first dictation.
    pub fn validate(&self) -> Result<(), ElevenLabsSttBuildError> {
        base_url(&self.base_url)?;
        if self.model.trim().is_empty() {
            return Err(ElevenLabsSttBuildError::EmptyModel);
        }
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ElevenLabsSttBuildError {
    #[error("the ElevenLabs URL is not a valid http(s) URL")]
    InvalidUrl,
    #[error("the ElevenLabs model name is empty")]
    EmptyModel,
    #[error("the ElevenLabs API key is not a valid header value")]
    InvalidKey,
    #[error("cannot build the HTTP client: {0}")]
    Client(String),
}

fn base_url(raw: &str) -> Result<url::Url, ElevenLabsSttBuildError> {
    url::Url::parse(raw)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some())
        .ok_or(ElevenLabsSttBuildError::InvalidUrl)
}

pub struct ElevenLabsTranscriber {
    http: reqwest::Client,
    url: String,
    models_url: String,
    model: String,
}

impl ElevenLabsTranscriber {
    pub fn new(config: ElevenLabsSttConfig) -> Result<Self, ElevenLabsSttBuildError> {
        config.validate()?;
        let base = base_url(&config.base_url)?;
        let root = base.as_str().trim_end_matches('/').to_owned();
        // The key lives in the client's default headers, marked sensitive so
        // that reqwest never prints it.
        let mut key = reqwest::header::HeaderValue::from_str(config.api_key.expose())
            .map_err(|_| ElevenLabsSttBuildError::InvalidKey)?;
        key.set_sensitive(true);
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(KEY_HEADER, key);
        let http = reqwest::Client::builder()
            .default_headers(headers)
            .connect_timeout(config.connect_timeout)
            .timeout(config.request_timeout)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| ElevenLabsSttBuildError::Client(e.without_url().to_string()))?;
        Ok(Self {
            http,
            url: format!("{root}/v1/speech-to-text"),
            models_url: format!("{root}/v1/models"),
            model: config.model,
        })
    }
}

/// The fields of the single-channel answer that matter; the rest is ignored.
#[derive(Deserialize)]
struct Reply {
    text: String,
    language_code: Option<String>,
}

fn transport(e: &reqwest::Error) -> TranscribeError {
    let kind = if e.is_timeout() {
        "timeout"
    } else if e.is_connect() {
        "connect"
    } else {
        "transport"
    };
    tracing::warn!(
        stt.engine = "elevenlabs",
        stt.failure = kind,
        "stt call failed"
    );
    TranscribeError::Unavailable(kind.to_owned())
}

/// Scribe answers ISO 639-3 (`ita`), sometimes 639-1: only a known language
/// becomes a two-letter code, anything else is "not reported".
fn language_code(raw: Option<String>) -> Option<String> {
    let raw = raw?.trim().to_ascii_lowercase();
    if raw.len() == 2 && raw.bytes().all(|b| b.is_ascii_lowercase()) {
        return Some(raw);
    }
    // Bibliographic variants (fre, ger, ...) are included: some sources use them.
    let two = match raw.as_str() {
        "ita" => "it",
        "eng" => "en",
        "spa" => "es",
        "fra" | "fre" => "fr",
        "deu" | "ger" => "de",
        "por" => "pt",
        "nld" | "dut" => "nl",
        "rus" => "ru",
        "pol" => "pl",
        "ron" | "rum" => "ro",
        "ces" | "cze" => "cs",
        "swe" => "sv",
        "dan" => "da",
        "nor" => "no",
        "fin" => "fi",
        "ell" | "gre" => "el",
        "tur" => "tr",
        "ukr" => "uk",
        "hun" => "hu",
        "cat" => "ca",
        "ara" => "ar",
        "heb" => "he",
        "hin" => "hi",
        "jpn" => "ja",
        "kor" => "ko",
        "zho" | "chi" => "zh",
        "vie" => "vi",
        "ind" => "id",
        _ => return None,
    };
    Some(two.to_owned())
}

#[async_trait]
impl SpeechTranscriber for ElevenLabsTranscriber {
    async fn is_up(&self) -> bool {
        self.http
            .get(&self.models_url)
            .timeout(Duration::from_secs(2))
            .send()
            .await
            .is_ok_and(|r| r.status().is_success())
    }

    // Only sizes are traced: neither the audio nor the text may reach a log.
    #[tracing::instrument(name = "stt.transcribe", skip_all, fields(stt.engine = "elevenlabs", stt.bytes = wav.len()))]
    async fn transcribe(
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
            .text("model_id", self.model.clone())
            .text("tag_audio_events", "false")
            .text("diarize", "false");
        if let Some(language) = language {
            form = form.text("language_code", language.to_owned());
        }
        let response = self
            .http
            .post(&self.url)
            .multipart(form)
            .send()
            .await
            .map_err(|e| transport(&e))?;
        let status = response.status();
        // The body of an error is not echoed: it is the engine's, not ours to log.
        if !status.is_success() {
            tracing::warn!(
                stt.engine = "elevenlabs",
                stt.status = status.as_u16(),
                "stt call refused"
            );
            return Err(if status.is_server_error() {
                TranscribeError::Unavailable(format!("HTTP {status}"))
            } else {
                TranscribeError::Failed(format!("HTTP {status}"))
            });
        }
        let bytes = response.bytes().await.map_err(|e| transport(&e))?;
        let reply: Reply = serde_json::from_slice(&bytes)
            .map_err(|_| TranscribeError::Failed("the answer is not the expected JSON".into()))?;
        Ok(Transcription {
            text: reply.text.trim().to_owned(),
            language: language_code(reply.language_code),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_codes_are_mapped_to_639_1() {
        for (raw, want) in [
            ("ita", Some("it")),
            ("ENG", Some("en")),
            ("it", Some("it")),
            ("fra", Some("fr")),
            ("deu", Some("de")),
            ("xyz", None),
            ("italian", None),
            ("", None),
        ] {
            assert_eq!(language_code(Some(raw.into())).as_deref(), want, "{raw}");
        }
        assert_eq!(language_code(None), None);
    }
}
