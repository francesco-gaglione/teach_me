//! The per-session prompt of each started call, held in memory between the
//! start request and the call's connection. It carries lesson text, so it is
//! never stored, logged or sent to the app: a restart drops it, as it drops
//! the connections.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use domain::{CallId, ContentLanguage, LessonId, UserId};
use time::OffsetDateTime;

use crate::calls::STALE_AFTER;

/// What a call session needs from its start. No `Debug`, so the prompt cannot
/// end up in a log by accident.
#[derive(Clone)]
pub struct CallPrompt {
    pub user_id: UserId,
    pub lesson_id: LessonId,
    pub language: ContentLanguage,
    /// System prompt of the call's LLM conversation.
    pub system_prompt: String,
    pub started_at: OffsetDateTime,
}

/// Registry keyed by call id. A concrete type and not a port: it is process
/// state of the single binary, with nothing to swap.
#[derive(Default)]
pub struct CallPrompts(Mutex<HashMap<CallId, CallPrompt>>);

impl CallPrompts {
    /// A user has one live prompt: the new call replaces the earlier ones. Also
    /// drops the entries of calls old enough to be stale, so starts that never
    /// connect do not pile up.
    pub(crate) fn insert(&self, id: CallId, prompt: CallPrompt) {
        let cutoff = prompt.started_at - STALE_AFTER;
        // A poisoned lock still holds a usable map: every write is one call.
        let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        map.retain(|_, p| p.user_id != prompt.user_id && p.started_at > cutoff);
        map.insert(id, prompt);
    }

    /// Forgets the prompt of a call that is over.
    pub(crate) fn remove(&self, id: CallId) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
    }

    /// `None` for an unknown call and for a call of another user.
    pub(crate) fn get(&self, user: UserId, id: CallId) -> Option<CallPrompt> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
            .filter(|p| p.user_id == user)
            .cloned()
    }
}

#[cfg(test)]
mod tests {
    use time::macros::datetime;
    use uuid::Uuid;

    use super::*;

    fn prompt(user: u128, started_at: OffsetDateTime) -> CallPrompt {
        CallPrompt {
            user_id: UserId::new(Uuid::from_u128(user)),
            lesson_id: LessonId::new(Uuid::from_u128(1)),
            language: ContentLanguage::En,
            system_prompt: "p".into(),
            started_at,
        }
    }

    fn held(prompts: &CallPrompts, user: u128, call: u128) -> bool {
        let user = UserId::new(Uuid::from_u128(user));
        prompts
            .get(user, CallId::new(Uuid::from_u128(call)))
            .is_some()
    }

    fn insert(prompts: &CallPrompts, call: u128, user: u128, at: OffsetDateTime) {
        prompts.insert(CallId::new(Uuid::from_u128(call)), prompt(user, at));
    }

    #[test]
    fn a_user_keeps_only_the_latest_call_and_stale_entries_of_others_go() {
        let prompts = CallPrompts::default();
        let t0 = datetime!(2026-12-10 10:00:00 UTC);
        insert(&prompts, 1, 1, t0);
        insert(&prompts, 2, 2, t0);
        insert(&prompts, 3, 1, t0);
        assert!(!held(&prompts, 1, 1));
        assert!(held(&prompts, 1, 3) && held(&prompts, 2, 2));
        insert(&prompts, 4, 1, t0 + STALE_AFTER);
        assert!(!held(&prompts, 2, 2));
    }
}
