//! Ending a voice call (contract `calls.md` §4.1): the real duration comes
//! from the conversation service when it can give it, the wall clock
//! otherwise, and a call is closed once.

use std::sync::Arc;

use domain::{
    CallConversations, CallId, CallRepository, Clock, ConversationDuration, UserId,
    minutes_from_seconds,
};

use crate::error::AppError;

/// The longest a call may last (`calls.md` §1).
pub const MAX_CALL_SECONDS: u32 = 1800;

/// A call still open after this long was never ended by the app (the limit
/// plus a margin, `calls.md` §4.3).
pub const STALE_AFTER: time::Duration = time::Duration::minutes(35);

/// What `POST /calls/{id}/end` answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallEnded {
    pub call_id: CallId,
    pub duration_seconds: u32,
    /// Includes this call.
    pub minutes_used_this_month: u64,
    pub monthly_threshold_minutes: u32,
    pub over_threshold: bool,
}

pub struct CallService {
    calls: Arc<dyn CallRepository>,
    conversations: Arc<dyn CallConversations>,
    clock: Arc<dyn Clock>,
    monthly_threshold_minutes: u32,
}

impl CallService {
    #[must_use]
    pub fn new(
        calls: Arc<dyn CallRepository>,
        conversations: Arc<dyn CallConversations>,
        clock: Arc<dyn Clock>,
        monthly_threshold_minutes: u32,
    ) -> Self {
        Self {
            calls,
            conversations,
            clock,
            monthly_threshold_minutes,
        }
    }

    /// Closes the call (`calls.md` §4.1). Idempotent: a closed call answers
    /// with its stored values, without asking the conversation service, and a
    /// different `conversation_id` is ignored. Never fails because of the
    /// conversation service.
    pub async fn end(
        &self,
        user: UserId,
        id: CallId,
        conversation_id: Option<&str>,
    ) -> Result<CallEnded, AppError> {
        let call = self.calls.get(user, id).await?.ok_or(AppError::NotFound)?;
        let stored = if let (Some(_), Some(seconds)) = (call.ended_at, call.duration_seconds) {
            seconds
        } else {
            let now = self.clock.now();
            let seconds = match conversation_id {
                Some(conversation) => match self.conversations.duration(conversation).await {
                    Ok(ConversationDuration::Ended(seconds)) => Some(seconds),
                    Ok(ConversationDuration::NotFound) | Err(_) => None,
                },
                None => None,
            }
            .unwrap_or_else(|| wall_clock_seconds(call.started_at, now));
            if self
                .calls
                .close(user, id, now, conversation_id, seconds)
                .await?
            {
                seconds
            } else {
                // A concurrent end won the race: answer with what it stored.
                self.calls
                    .get(user, id)
                    .await?
                    .and_then(|c| c.duration_seconds)
                    .ok_or(AppError::NotFound)?
            }
        };
        let month = self.calls.month_seconds(user, self.clock.now()).await?;
        let minutes = minutes_from_seconds(month);
        Ok(CallEnded {
            call_id: id,
            duration_seconds: stored,
            minutes_used_this_month: minutes,
            monthly_threshold_minutes: self.monthly_threshold_minutes,
            over_threshold: minutes >= u64::from(self.monthly_threshold_minutes),
        })
    }
}

impl CallService {
    /// Closes the calls that were never ended (`calls.md` §4.3) and returns
    /// how many this pass closed. The duration is the one of the conversation
    /// service as read (no cap), 0 when it has no such conversation, and the
    /// limit when it cannot be read or the call has no conversation id. One
    /// call failing does not stop the others.
    pub async fn close_stale(&self) -> Result<usize, AppError> {
        let now = self.clock.now();
        let open = self.calls.open_started_before(now - STALE_AFTER).await?;
        let mut closed = 0;
        for call in open {
            let seconds = match call.conversation_id.as_deref() {
                Some(conversation) => match self.conversations.duration(conversation).await {
                    Ok(ConversationDuration::Ended(seconds)) => seconds,
                    Ok(ConversationDuration::NotFound) => 0,
                    Err(_) => MAX_CALL_SECONDS,
                },
                None => MAX_CALL_SECONDS,
            };
            match self
                .calls
                .close(
                    call.user_id,
                    call.id,
                    now,
                    call.conversation_id.as_deref(),
                    seconds,
                )
                .await
            {
                Ok(true) => closed += 1,
                // The app ended it meanwhile.
                Ok(false) => {}
                Err(error) => {
                    tracing::warn!(call = %call.id, %error, "could not close a stale call");
                }
            }
        }
        Ok(closed)
    }
}

/// Time since the start, between 0 and the call limit: a call cannot last
/// longer than the limit, and a clock that went back must not store a negative.
fn wall_clock_seconds(started_at: time::OffsetDateTime, now: time::OffsetDateTime) -> u32 {
    let elapsed = (now - started_at).whole_seconds();
    u32::try_from(elapsed.clamp(0, i64::from(MAX_CALL_SECONDS))).unwrap_or(MAX_CALL_SECONDS)
}
