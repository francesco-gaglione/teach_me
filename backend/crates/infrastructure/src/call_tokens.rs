//! `CallTokens` over `ElevenLabs` Agents:
//! `GET {base}/v1/convai/conversation/token?agent_id=<id>`. Neither the token
//! nor the key is ever logged; failures log only a short kind.

use std::time::Duration;

use crate::elevenlabs::{ClientError, client, root_url};
use async_trait::async_trait;
use domain::{CallTokenError, CallTokens, IssuedToken, Secret};
use serde::Deserialize;

#[derive(Debug, Clone)]
pub struct ElevenLabsCallTokensConfig {
    /// Base URL, without `/v1/...` (regional hosts, a fake server in tests).
    pub base_url: String,
    pub agent_id: String,
    /// Sent only in the `xi-api-key` header; `Debug` redacts it.
    pub api_key: Secret,
    pub connect_timeout: Duration,
    pub request_timeout: Duration,
}

impl ElevenLabsCallTokensConfig {
    pub const DEFAULT_BASE_URL: &'static str = "https://api.elevenlabs.io";

    #[must_use]
    pub fn new(agent_id: String, api_key: Secret) -> Self {
        Self {
            base_url: Self::DEFAULT_BASE_URL.to_owned(),
            agent_id,
            api_key,
            connect_timeout: Duration::from_secs(3),
            request_timeout: Duration::from_secs(10),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ElevenLabsCallTokensBuildError {
    #[error("the ElevenLabs URL is not a valid http(s) URL")]
    InvalidUrl,
    #[error("the ElevenLabs API key is not a valid header value")]
    InvalidKey,
    #[error("the ElevenLabs agent id is empty")]
    EmptyAgentId,
    #[error("cannot build the HTTP client: {0}")]
    Client(String),
}

pub struct ElevenLabsCallTokens {
    http: reqwest::Client,
    url: url::Url,
}

impl ElevenLabsCallTokens {
    pub fn new(
        config: &ElevenLabsCallTokensConfig,
    ) -> Result<Self, ElevenLabsCallTokensBuildError> {
        if config.agent_id.trim().is_empty() {
            return Err(ElevenLabsCallTokensBuildError::EmptyAgentId);
        }
        let mut url = root_url(&config.base_url)
            .and_then(|r| url::Url::parse(&r).ok())
            .filter(|u| !u.cannot_be_a_base())
            .ok_or(ElevenLabsCallTokensBuildError::InvalidUrl)?;
        url.path_segments_mut()
            .map_err(|()| ElevenLabsCallTokensBuildError::InvalidUrl)?
            .pop_if_empty()
            .extend(["v1", "convai", "conversation", "token"]);
        // The query serializer percent-encodes the id.
        url.query_pairs_mut()
            .append_pair("agent_id", &config.agent_id);
        let http = client(
            &config.api_key,
            config.connect_timeout,
            config.request_timeout,
        )
        .map_err(|e| match e {
            ClientError::InvalidKey => ElevenLabsCallTokensBuildError::InvalidKey,
            ClientError::Build(m) => ElevenLabsCallTokensBuildError::Client(m),
        })?;
        Ok(Self { http, url })
    }
}

#[derive(Deserialize)]
struct Reply {
    token: Option<String>,
    conversation_id: Option<String>,
}

fn failed(kind: &str) -> CallTokenError {
    tracing::warn!(call.failure = kind, "issuing a call token failed");
    CallTokenError::Failed(kind.to_owned())
}

#[async_trait]
impl CallTokens for ElevenLabsCallTokens {
    async fn issue(&self) -> Result<IssuedToken, CallTokenError> {
        let response = self.http.get(self.url.clone()).send().await.map_err(|e| {
            failed(if e.is_timeout() {
                "timeout"
            } else if e.is_connect() {
                "connect"
            } else {
                "transport"
            })
        })?;
        let status = response.status();
        let bytes = response.bytes().await.map_err(|_| failed("body"))?;
        if !status.is_success() {
            // The error body never carries the token; truncated like the
            // other adapters do.
            let text = String::from_utf8_lossy(&bytes);
            let cut: String = text.chars().take(200).collect();
            tracing::warn!(http.status = status.as_u16(), body = %cut, "call token refused");
            return Err(CallTokenError::Failed("status".to_owned()));
        }
        let reply: Reply = serde_json::from_slice(&bytes).map_err(|_| failed("body"))?;
        let token = reply
            .token
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| failed("no_token"))?;
        // An unusable id is dropped, not an error: only the token is vital.
        let conversation_id = reply.conversation_id.filter(|c| !c.trim().is_empty());
        Ok(IssuedToken {
            token,
            conversation_id,
        })
    }
}
