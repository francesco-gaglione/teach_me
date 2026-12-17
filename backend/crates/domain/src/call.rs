//! Voice calls with a teacher (ADR 0026): the bookkeeping of one call.

use time::OffsetDateTime;

use crate::ids::{CallId, LessonId, UserId};

/// One call. Only its times and length are kept, never its content
/// (ADR 0026 §8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub id: CallId,
    pub user_id: UserId,
    /// `None` once the lesson was deleted: the call stays, its minutes were billed.
    pub lesson_id: Option<LessonId>,
    pub started_at: OffsetDateTime,
    /// `None` while the call is open.
    pub ended_at: Option<OffsetDateTime>,
    /// The `ElevenLabs` conversation id: stored at the start when the token
    /// answer carries it, otherwise set when the app reports the end.
    pub conversation_id: Option<String>,
    /// Set together with `ended_at`.
    pub duration_seconds: Option<u32>,
}

impl Call {
    /// A call that has just started.
    #[must_use]
    pub fn start(id: CallId, user_id: UserId, lesson_id: LessonId, at: OffsetDateTime) -> Self {
        Self {
            id,
            user_id,
            lesson_id: Some(lesson_id),
            started_at: at,
            ended_at: None,
            conversation_id: None,
            duration_seconds: None,
        }
    }

    #[must_use]
    pub fn is_open(&self) -> bool {
        self.ended_at.is_none()
    }
}

/// Whole minutes of a total in seconds, rounded up: the unit the monthly
/// threshold is expressed in (ADR 0026 §11).
#[must_use]
pub fn minutes_from_seconds(seconds: u64) -> u64 {
    seconds.div_ceil(60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minutes_round_up_to_whole_minutes() {
        for (seconds, minutes) in [(0, 0), (1, 1), (59, 1), (60, 1), (61, 2), (3600, 60)] {
            assert_eq!(minutes_from_seconds(seconds), minutes, "{seconds}s");
        }
    }
}
