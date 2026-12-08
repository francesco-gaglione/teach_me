//! Lists the Italian voices of the `ElevenLabs` account
//! (`GET {base}/v2/voices`), so the read-aloud choice follows the account
//! instead of a configured list.
//!
//! Errors carry only the kind of the failure and the HTTP status: the body is
//! the engine's, not ours to log.

use std::time::Duration;

use domain::{Secret, Voice};
use serde::Deserialize;

use super::elevenlabs::{VOICE_PREFIX, is_valid_label, is_valid_voice_id};
use crate::elevenlabs::{ClientError, client, root_url};

/// The most voices offered, so the samples queued for them stay bounded.
pub const MAX_VOICES: usize = 20;
const MAX_PAGES: usize = 10;
const PAGE_SIZE: &str = "100";
const MAX_LABEL_CHARS: usize = 40;

#[derive(Debug, Clone)]
pub struct ElevenLabsVoiceListConfig {
    /// Base URL, without `/v2/...`.
    pub base_url: String,
    /// Sent only in the `xi-api-key` header; `Debug` redacts it.
    pub api_key: Secret,
    pub connect_timeout: Duration,
    pub request_timeout: Duration,
}

impl ElevenLabsVoiceListConfig {
    #[must_use]
    pub fn new(api_key: Secret) -> Self {
        Self {
            base_url: super::ElevenLabsTtsConfig::DEFAULT_BASE_URL.to_owned(),
            api_key,
            connect_timeout: Duration::from_secs(5),
            request_timeout: Duration::from_secs(15),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ElevenLabsVoiceListError {
    #[error("the ElevenLabs URL is not a valid http(s) URL")]
    InvalidUrl,
    #[error("the ElevenLabs API key is not a valid header value")]
    InvalidKey,
    #[error("cannot build the HTTP client: {0}")]
    Client(String),
    /// Connect error, timeout or a broken connection.
    #[error("the voice list request failed: {0}")]
    Network(String),
    /// 401 (bad key) and 429 (rate limit) included.
    #[error("the voice list request was refused: HTTP {0}")]
    Status(u16),
    #[error("the voice list answer is not the expected JSON")]
    BadResponse,
}

pub struct ElevenLabsVoiceLister {
    http: reqwest::Client,
    url: String,
}

#[derive(Deserialize)]
struct Page {
    #[serde(default)]
    voices: Vec<RemoteVoice>,
    #[serde(default)]
    has_more: bool,
    #[serde(default)]
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
struct RemoteVoice {
    #[serde(default)]
    voice_id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    verified_languages: Option<Vec<VerifiedLanguage>>,
    #[serde(default)]
    labels: Option<std::collections::HashMap<String, serde_json::Value>>,
}

#[derive(Deserialize)]
struct VerifiedLanguage {
    #[serde(default)]
    language: Option<String>,
}

impl RemoteVoice {
    fn is_italian(&self) -> bool {
        let verified = self.verified_languages.iter().flatten().any(|v| {
            v.language
                .as_deref()
                .is_some_and(|l| l.trim().eq_ignore_ascii_case("it"))
        });
        let labelled = self
            .labels
            .as_ref()
            .and_then(|l| l.get("language"))
            .and_then(serde_json::Value::as_str)
            .is_some_and(|l| {
                let l = l.trim();
                l.eq_ignore_ascii_case("it") || l.eq_ignore_ascii_case("italian")
            });
        verified || labelled
    }

    /// `None` when the voice cannot be offered: no name, or an id that would
    /// not be a valid voice id.
    fn into_voice(self) -> Option<Voice> {
        let label: String = self
            .name?
            .trim()
            .chars()
            .take(MAX_LABEL_CHARS)
            .collect::<String>()
            .trim_end()
            .to_owned();
        let id = format!("{VOICE_PREFIX}{}", self.voice_id?);
        (is_valid_label(&label) && is_valid_voice_id(&id)).then_some(Voice { id, label })
    }
}

impl ElevenLabsVoiceLister {
    pub fn new(config: &ElevenLabsVoiceListConfig) -> Result<Self, ElevenLabsVoiceListError> {
        let root = root_url(&config.base_url).ok_or(ElevenLabsVoiceListError::InvalidUrl)?;
        let http = client(
            &config.api_key,
            config.connect_timeout,
            config.request_timeout,
        )
        .map_err(|e| match e {
            ClientError::InvalidKey => ElevenLabsVoiceListError::InvalidKey,
            ClientError::Build(m) => ElevenLabsVoiceListError::Client(m),
        })?;
        Ok(Self {
            http,
            url: format!("{root}/v2/voices"),
        })
    }

    /// The Italian voices, sorted by label then id, at most [`MAX_VOICES`].
    /// Any failure is an error, never a partial list: the caller keeps the
    /// last good one.
    pub async fn list_italian(&self) -> Result<Vec<Voice>, ElevenLabsVoiceListError> {
        let mut voices: Vec<Voice> = Vec::new();
        let mut token: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let page = self.fetch_page(token.as_deref()).await?;
            voices.extend(
                page.voices
                    .into_iter()
                    .filter(RemoteVoice::is_italian)
                    .filter_map(RemoteVoice::into_voice),
            );
            match page.next_page_token {
                Some(next) if page.has_more && !next.is_empty() => token = Some(next),
                _ => break,
            }
        }
        voices.sort_by(|a, b| (&a.label, &a.id).cmp(&(&b.label, &b.id)));
        voices.dedup_by(|a, b| a.id == b.id);
        voices.truncate(MAX_VOICES);
        Ok(voices)
    }

    async fn fetch_page(&self, token: Option<&str>) -> Result<Page, ElevenLabsVoiceListError> {
        let mut url =
            url::Url::parse(&self.url).map_err(|_| ElevenLabsVoiceListError::InvalidUrl)?;
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("page_size", PAGE_SIZE)
                .append_pair("include_total_count", "false");
            if let Some(token) = token {
                q.append_pair("next_page_token", token);
            }
        }
        let response = self.http.get(url).send().await.map_err(|e| {
            let kind = if e.is_timeout() {
                "timeout"
            } else if e.is_connect() {
                "connect"
            } else {
                "transport"
            };
            tracing::warn!(
                tts.engine = "elevenlabs",
                tts.failure = kind,
                "voice list failed"
            );
            ElevenLabsVoiceListError::Network(kind.to_owned())
        })?;
        let status = response.status();
        if !status.is_success() {
            tracing::warn!(
                tts.engine = "elevenlabs",
                tts.status = status.as_u16(),
                "voice list refused"
            );
            return Err(ElevenLabsVoiceListError::Status(status.as_u16()));
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|_| ElevenLabsVoiceListError::Network("transport".to_owned()))?;
        serde_json::from_slice(&bytes).map_err(|_| ElevenLabsVoiceListError::BadResponse)
    }
}
