use async_trait::async_trait;

/// What the voice service gives to open one conversation.
#[derive(Clone, PartialEq, Eq)]
pub struct IssuedToken {
    /// Opaque, short-lived; handed to the app and never logged or stored.
    pub token: String,
    /// The service's id of the conversation, when the answer carries it
    /// (contracts/calls.md §4.3). Optional: its absence never fails a start.
    pub conversation_id: Option<String>,
}

// Hand-written so that the token can never reach a log through `{:?}`.
impl std::fmt::Debug for IssuedToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IssuedToken")
            .field("token", &"<redacted>")
            .field("conversation_id", &self.conversation_id)
            .finish()
    }
}

/// The token could not be issued: the service is unreachable, slow, refused,
/// or answered without a usable token. One variant: the caller maps all of
/// them to the same upstream failure.
#[derive(Debug, thiserror::Error)]
pub enum CallTokenError {
    #[error("conversation token issuance failed: {0}")]
    Failed(String),
}

/// Issues the token the app uses to open a voice conversation with the
/// configured teacher agent (contracts/calls.md §3.1).
#[async_trait]
pub trait CallTokens: Send + Sync {
    /// Implementations must never log the token or the API key.
    async fn issue(&self) -> Result<IssuedToken, CallTokenError>;
}
