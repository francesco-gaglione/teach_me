use async_trait::async_trait;

/// What the conversation service says about one conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationDuration {
    /// The conversation is over; its real length in seconds, as the service
    /// reports it (no cap).
    Ended(u32),
    /// The service confirms that no such conversation exists (the call never
    /// opened).
    NotFound,
}

/// The duration could not be read: the service is unreachable, slow, answered
/// with something unusable, or the conversation is not over yet.
#[derive(Debug, thiserror::Error)]
pub enum CallConversationError {
    #[error("conversation service failed: {0}")]
    Failed(String),
}

/// Reads the real length of a voice conversation from the service that ran it
/// (ADR 0026 §8). Apart from the token issuance, so that closing a call never
/// depends on it.
#[async_trait]
pub trait CallConversations: Send + Sync {
    /// Implementations must not log the id's content beyond what the failure
    /// needs, and must answer quickly: ending a call never waits for long.
    async fn duration(
        &self,
        conversation_id: &str,
    ) -> Result<ConversationDuration, CallConversationError>;
}
