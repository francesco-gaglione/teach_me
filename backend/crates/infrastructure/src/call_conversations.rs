//! `CallConversations` over `ElevenLabs` Agents: `GET {base}/v1/convai/conversations/{id}`.
//! Ending a call must always answer, so the timeouts are short. Nothing of the
//! answer is logged or kept (ADR 0026 §8), and neither is the key.

use std::time::Duration;

use crate::elevenlabs::{ClientError, client, root_url};
use async_trait::async_trait;
use domain::{CallConversationError, CallConversations, ConversationDuration, Secret};
use reqwest::StatusCode;
use serde::Deserialize;

#[derive(Debug, Clone)]
pub struct ElevenLabsConversationsConfig {
    /// Base URL, without `/v1/...` (regional hosts, a fake server in tests).
    pub base_url: String,
    /// Sent only in the `xi-api-key` header; `Debug` redacts it.
    pub api_key: Secret,
    pub connect_timeout: Duration,
    pub request_timeout: Duration,
}

impl ElevenLabsConversationsConfig {
    pub const DEFAULT_BASE_URL: &'static str = "https://api.elevenlabs.io";

    #[must_use]
    pub fn new(api_key: Secret) -> Self {
        Self {
            base_url: Self::DEFAULT_BASE_URL.to_owned(),
            api_key,
            connect_timeout: Duration::from_secs(3),
            request_timeout: Duration::from_secs(5),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ElevenLabsConversationsBuildError {
    #[error("the ElevenLabs URL is not a valid http(s) URL")]
    InvalidUrl,
    #[error("the ElevenLabs API key is not a valid header value")]
    InvalidKey,
    #[error("cannot build the HTTP client: {0}")]
    Client(String),
}

pub struct ElevenLabsConversations {
    http: reqwest::Client,
    root: url::Url,
}

impl ElevenLabsConversations {
    pub fn new(
        config: &ElevenLabsConversationsConfig,
    ) -> Result<Self, ElevenLabsConversationsBuildError> {
        let root = root_url(&config.base_url)
            .and_then(|r| url::Url::parse(&r).ok())
            .filter(|u| !u.cannot_be_a_base())
            .ok_or(ElevenLabsConversationsBuildError::InvalidUrl)?;
        let http = client(
            &config.api_key,
            config.connect_timeout,
            config.request_timeout,
        )
        .map_err(|e| match e {
            ClientError::InvalidKey => ElevenLabsConversationsBuildError::InvalidKey,
            ClientError::Build(m) => ElevenLabsConversationsBuildError::Client(m),
        })?;
        Ok(Self { http, root })
    }

    /// The id goes in as one path segment, so a `/` or `?` in it cannot
    /// reach another resource.
    fn url(&self, conversation_id: &str) -> Option<url::Url> {
        let mut url = self.root.clone();
        url.path_segments_mut().ok()?.pop_if_empty().extend([
            "v1",
            "convai",
            "conversations",
            conversation_id,
        ]);
        Some(url)
    }
}

#[derive(Deserialize)]
struct Reply {
    status: String,
    metadata: Option<Metadata>,
}

#[derive(Deserialize)]
struct Metadata {
    call_duration_secs: Option<u64>,
}

fn failed(kind: &str) -> CallConversationError {
    tracing::warn!(call.failure = kind, "reading a call conversation failed");
    CallConversationError::Failed(kind.to_owned())
}

#[async_trait]
impl CallConversations for ElevenLabsConversations {
    async fn duration(
        &self,
        conversation_id: &str,
    ) -> Result<ConversationDuration, CallConversationError> {
        // `.` and `..` would be resolved away by any URL parser: they are no
        // conversation id, so the service is not asked.
        if matches!(conversation_id, "." | "..") {
            return Ok(ConversationDuration::NotFound);
        }
        let url = self.url(conversation_id).ok_or_else(|| failed("url"))?;
        let response = self.http.get(url).send().await.map_err(|e| {
            failed(if e.is_timeout() {
                "timeout"
            } else if e.is_connect() {
                "connect"
            } else {
                "transport"
            })
        })?;
        match response.status() {
            StatusCode::NOT_FOUND => return Ok(ConversationDuration::NotFound),
            s if !s.is_success() => return Err(failed("status")),
            _ => {}
        }
        let bytes = response.bytes().await.map_err(|_| failed("body"))?;
        let reply: Reply = serde_json::from_slice(&bytes).map_err(|_| failed("body"))?;
        // `processing`: the call is over and only the analysis runs.
        if !matches!(reply.status.as_str(), "done" | "processing") {
            return Err(failed("not_finished"));
        }
        let seconds = reply
            .metadata
            .and_then(|m| m.call_duration_secs)
            .and_then(|s| u32::try_from(s).ok())
            .ok_or_else(|| failed("body"))?;
        Ok(ConversationDuration::Ended(seconds))
    }
}
