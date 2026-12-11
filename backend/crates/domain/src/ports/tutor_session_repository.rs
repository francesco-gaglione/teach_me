use async_trait::async_trait;
use time::OffsetDateTime;

use super::RepositoryError;
use crate::ids::{TopicId, TutorSessionId, UserId};
use crate::skill::SkillKey;
use crate::tutor_session::{IntegratedProblem, SessionResult, Slot, TutorSession};

/// Tutor sessions and their slots (`docs/contracts/chat.md` §6).
///
/// Every method is scoped to `user`: a session or topic that is not the
/// user's behaves as if it did not exist.
#[async_trait]
pub trait TutorSessionRepository: Send + Sync {
    /// [`RepositoryError::Conflict`] when the topic already has an open
    /// (`preparing` or `active`) session, checked by the store so concurrent
    /// creations cannot both win; [`RepositoryError::MissingParent`] when the
    /// topic is not the user's.
    async fn create_session(
        &self,
        user: UserId,
        session: &TutorSession,
    ) -> Result<(), RepositoryError>;
    async fn get_session(
        &self,
        user: UserId,
        id: TutorSessionId,
    ) -> Result<Option<TutorSession>, RepositoryError>;
    /// The `preparing` or `active` session of the topic, if any.
    async fn open_session(
        &self,
        user: UserId,
        topic: TopicId,
    ) -> Result<Option<TutorSession>, RepositoryError>;
    /// Overwrites `status`, `result` and `finished_at` (`activate`, `finish`,
    /// `abandon`), but only while the stored session is open (`preparing` or
    /// `active`); writing `active` also needs it to be `preparing`, so a closed
    /// session is never reopened by a stale copy. [`RepositoryError::NotFound`]
    /// when the session is gone; [`RepositoryError::Conflict`] when it is there
    /// but no longer accepts the write.
    async fn update_session(
        &self,
        user: UserId,
        session: &TutorSession,
    ) -> Result<(), RepositoryError>;
    /// Stores the integrated problem of a final assessment and moves the
    /// session `preparing` -> `active` in one write (touching
    /// `last_message_at` with `now`), so a session never is
    /// active without its problem. [`RepositoryError::NotFound`] when the
    /// session is gone; [`RepositoryError::Conflict`] when it is not
    /// `preparing` (abandoned meanwhile, or already activated).
    async fn activate_with_problem(
        &self,
        user: UserId,
        id: TutorSessionId,
        problem: &IntegratedProblem,
        now: OffsetDateTime,
    ) -> Result<(), RepositoryError>;
    /// The problem stored by [`Self::activate_with_problem`], if any.
    async fn integrated_problem(
        &self,
        user: UserId,
        id: TutorSessionId,
    ) -> Result<Option<IntegratedProblem>, RepositoryError>;
    /// Replaces the `result` of a session that is `finished`, only for a
    /// surprise session started for a recheck, a diagnostic or an assessment: a slot was still
    /// `pending` when it finished and the grading came later (`chat.md` §6.1,
    /// §6.5). The only write a closed session accepts. [`RepositoryError::NotFound`] when the session
    /// is gone; [`RepositoryError::Conflict`] when it is not such a session.
    async fn update_finished_result(
        &self,
        user: UserId,
        id: TutorSessionId,
        result: &SessionResult,
    ) -> Result<(), RepositoryError>;
    /// The `finished` assessment sessions of the user's topic, oldest first:
    /// what the cooldown and the `passed` state of a branch or of the final
    /// assessment read next to the assessment lessons (`skills.md` §7.8).
    /// Empty when the topic is not the user's.
    async fn finished_assessments(
        &self,
        user: UserId,
        topic: TopicId,
    ) -> Result<Vec<TutorSession>, RepositoryError>;
    /// Records the time of the last message of the session, only while it is
    /// open. [`RepositoryError::NotFound`] when the session is gone;
    /// [`RepositoryError::Conflict`] when it is closed.
    async fn touch_session(
        &self,
        user: UserId,
        id: TutorSessionId,
        at: OffsetDateTime,
    ) -> Result<(), RepositoryError>;
    /// Open sessions of ANY user whose last message is older than `idle_before`
    /// (a background sweep, so not scoped), oldest first.
    async fn idle_sessions(
        &self,
        idle_before: OffsetDateTime,
    ) -> Result<Vec<(UserId, TutorSession)>, RepositoryError>;

    /// The closed (`finished` or `abandoned`) sessions of the topic the
    /// `tutor_grading` job must visit, oldest first: those with a `pending`
    /// slot, those with a `diagnostic` or `surprise` slot graded since
    /// `graded_since`, whose evidence a crash may have lost, and the finished
    /// ones with a `void` slot of those kinds, whose late hooks a crash may have
    /// skipped (`chat.md` §6.5). A void slot has no time of its own, so these
    /// are all listed and the caller tells which ones are stale.
    /// Open sessions are left to their own turns.
    async fn sessions_to_settle(
        &self,
        user: UserId,
        topic: TopicId,
        graded_since: OffsetDateTime,
    ) -> Result<Vec<TutorSession>, RepositoryError>;

    /// The topics, of ANY user, that have a closed session with a `pending`
    /// slot the `tutor_grading` job could grade (one with a skill). A
    /// background sweep, so not scoped: it finds the work that no job was
    /// queued for (a failed enqueue, a crash after the close).
    async fn topics_with_pending_slots(&self) -> Result<Vec<TopicId>, RepositoryError>;

    /// The skills of the topic whose recheck answer waits for its grade: the
    /// skill of every `pending` slot of a closed `for_recheck` session. Read by
    /// the next step to not offer the same recheck again (one cheap query,
    /// whatever the history of the topic).
    async fn skills_with_pending_recheck(
        &self,
        user: UserId,
        topic: TopicId,
    ) -> Result<Vec<SkillKey>, RepositoryError>;

    /// [`RepositoryError::Duplicate`] when the session already has a slot at
    /// that `position`; [`RepositoryError::Conflict`] when it already has an
    /// `open` slot (one at a time); [`RepositoryError::MissingParent`] when
    /// the session is not the user's.
    async fn create_slot(&self, user: UserId, slot: &Slot) -> Result<(), RepositoryError>;
    /// The slot with status `open`, if any.
    async fn open_slot(
        &self,
        user: UserId,
        session: TutorSessionId,
    ) -> Result<Option<Slot>, RepositoryError>;
    /// By `position`.
    async fn slots(
        &self,
        user: UserId,
        session: TutorSessionId,
    ) -> Result<Vec<Slot>, RepositoryError>;
    /// Overwrites `question_text`, `status`, `verdict`, `answer_message_id`,
    /// `feedback`, `retry_count`, `asked_at` and `graded_at`, but only while the
    /// stored slot is `open` or `pending` (a graded or void slot is final). The
    /// write is the claim on the slot: of two gradings, the one that gets
    /// `Ok` is the only one that may write evidence.
    /// [`RepositoryError::NotFound`] when gone; [`RepositoryError::Conflict`]
    /// when it is there but final.
    async fn update_slot(&self, user: UserId, slot: &Slot) -> Result<(), RepositoryError>;
}
