//! Tutor session lifecycle (`docs/contracts/chat.md` §6.1): opening, resuming,
//! reading and abandoning a topic's session, and the sessions that
//! `next-step/start` opens in chat. No tool logic and no grading here.

use std::sync::Arc;

use domain::{
    AssessmentStatus, Clock, EvidenceRepository, IdGenerator, IntegratedProblem, LevelChange,
    MessageId, MissionRepository, NextStepKind, OpenedFrom, Probe, RUBRIC_MAX_CHARS,
    RepositoryError, SESSION_IDLE_LIMIT, SessionKind, SessionResult, SkillBranch, SkillKey,
    SkillRepository, SkillStatus, Slot, SlotId, SlotKind, SlotPlan, SlotStatus, Topic, TopicEvent,
    TopicEventPayload, TopicEventPublisher, TopicId, TopicRepository, TutorMode, TutorRuleError,
    TutorSession, TutorSessionId, TutorSessionRepository, TutorSessionStatus, UserId,
};
use time::OffsetDateTime;

use crate::error::{AppError, ConflictReason};
use crate::jobs::JobService;
use crate::surprise::{SurpriseChecks, SurpriseChoice};
use crate::time_util::now_millis;
use crate::tutor_mode::SessionTurn;

/// Result of `open`: the session and whether this call created it
/// (`201`) or resumed an exam session (`200`).
#[derive(Debug, Clone)]
pub struct OpenedSession {
    pub session: TutorSession,
    pub created: bool,
}

/// An exam session is resumed, never replaced: `diagnostic`, `assessment`, or a
/// surprise session started for a `recheck` step (§6.1). A plain surprise
/// session (the one offered when the Tutor opens) is not.
#[must_use]
pub fn is_exam_session(session: &TutorSession) -> bool {
    match session.mode {
        TutorMode::Diagnostic | TutorMode::Assessment => true,
        TutorMode::Surprise => session.for_recheck,
        TutorMode::Interview | TutorMode::Free => false,
    }
}

/// The rubric of a `surprise` slot in chat, composed with no LLM call from the
/// skill's description and what the probe checks (§6.2). Clamped to the
/// bound of a rubric so that creating the slot cannot fail on a long text.
#[must_use]
pub fn surprise_rubric(description: &str, probe: Probe) -> String {
    let checks = match probe {
        Probe::Standard => "applies the skill correctly to a new case, in their own words",
        Probe::EdgeCase => "handles an edge case of the skill, where the usual rule is not enough",
        Probe::TeachBack => "explains the skill clearly enough to teach it to someone else",
    };
    let description = description.trim();
    let text = if description.is_empty() {
        format!("The answer shows that the person {checks}.")
    } else {
        format!("Skill: {description}\nThe answer shows that the person {checks}.")
    };
    text.chars().take(RUBRIC_MAX_CHARS).collect()
}

pub struct TutorSessionService {
    sessions: Arc<dyn TutorSessionRepository>,
    topics: Arc<dyn TopicRepository>,
    missions: Arc<dyn MissionRepository>,
    skills: Arc<dyn SkillRepository>,
    /// Read for the level changes of an assessment's result.
    evidence: Arc<dyn EvidenceRepository>,
    surprise: Arc<SurpriseChecks>,
    events: Arc<dyn TopicEventPublisher>,
    clock: Arc<dyn Clock>,
    ids: Arc<dyn IdGenerator>,
    /// Queues the `tutor_grading` job when a session closes with answers
    /// still to grade (`chat.md` §6.5).
    jobs: Arc<JobService>,
}

impl TutorSessionService {
    #[must_use]
    #[allow(clippy::too_many_arguments)] // wiring of ports, as other services
    pub fn new(
        sessions: Arc<dyn TutorSessionRepository>,
        topics: Arc<dyn TopicRepository>,
        missions: Arc<dyn MissionRepository>,
        skills: Arc<dyn SkillRepository>,
        evidence: Arc<dyn EvidenceRepository>,
        surprise: Arc<SurpriseChecks>,
        events: Arc<dyn TopicEventPublisher>,
        clock: Arc<dyn Clock>,
        ids: Arc<dyn IdGenerator>,
        jobs: Arc<JobService>,
    ) -> Self {
        Self {
            sessions,
            topics,
            missions,
            skills,
            evidence,
            surprise,
            events,
            clock,
            ids,
            jobs,
        }
    }

    /// `session_updated` (chat.md §3): the session as it is now.
    fn publish(&self, session: &TutorSession) {
        self.events.publish(TopicEvent {
            topic_id: session.topic_id,
            at: now_millis(self.clock.as_ref()),
            payload: TopicEventPayload::SessionUpdated(session.clone()),
        });
    }

    async fn require_topic(&self, user: UserId, id: TopicId) -> Result<Topic, AppError> {
        self.topics.get(user, id).await?.ok_or(AppError::NotFound)
    }

    /// The topic's open session. One that has had no message for more than
    /// [`SESSION_IDLE_LIMIT`] is abandoned here and reported as none, so every path
    /// (read, send, start) sees the same state. The topic must be the user's.
    pub async fn live_session(
        &self,
        user: UserId,
        topic_id: TopicId,
    ) -> Result<Option<TutorSession>, AppError> {
        let Some(mut session) = self.sessions.open_session(user, topic_id).await? else {
            return Ok(None);
        };
        let now = now_millis(self.clock.as_ref());
        if !session.is_idle(now) {
            return Ok(Some(session));
        }
        // The evidence it recorded stays: only the session is closed.
        match self.close(user, &mut session, Closing::Abandon, now).await {
            Ok(()) => {
                tracing::info!(session_id = %session.id, idle_limit_hours = SESSION_IDLE_LIMIT.whole_hours(), "abandoned an idle tutor session");
                Ok(None)
            }
            // Someone closed it first: either way there is no live session to
            // report (a newer one is found by the caller's own checks).
            Err(AppError::Conflict(ConflictReason::SessionClosed)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// What a turn of the session needs to know when it starts: the session if
    /// it is still open and active, its open slot and the map of its branch.
    /// `answer` is the person's message of the turn. `None` when the session
    /// closed meanwhile (a retry after an abandon) or is still `preparing`: the
    /// turn then follows the rules of no session. The exception is a retried
    /// turn whose answer was already graded in a recheck session that this
    /// grading finished: it is replayed in that session.
    pub async fn turn_view(
        &self,
        user: UserId,
        session: TutorSessionId,
        answer: Option<MessageId>,
    ) -> Result<Option<SessionTurn>, AppError> {
        let Some(session) = self.sessions.get_session(user, session).await? else {
            return Ok(None);
        };
        let open_slot = self.sessions.open_slot(user, session.id).await?;
        // The slot whose answer is this turn's message: the turn is a retry of
        // one that already graded (or left pending) that answer (`chat.md`
        // §6.3). Only a surprise session replays: it is the one with slots.
        let answered_slot = match (session.mode, answer) {
            (TutorMode::Surprise, Some(a)) => self
                .sessions
                .slots(user, session.id)
                .await?
                .into_iter()
                .find(|s| {
                    s.answer_message_id == Some(a)
                        && matches!(s.status, SlotStatus::Graded | SlotStatus::Pending)
                }),
            _ => None,
        };
        let branches = if session.mode.is_exam() {
            self.skills.branches(user, session.topic_id).await?
        } else {
            Vec::new()
        };
        Ok(SessionTurn::new(
            session,
            open_slot,
            answered_slot,
            &branches,
        ))
    }

    /// `GET /topics/{id}/tutor-sessions/current`: `NotFound` when there is none.
    pub async fn current(&self, user: UserId, topic_id: TopicId) -> Result<TutorSession, AppError> {
        self.require_topic(user, topic_id).await?;
        self.live_session(user, topic_id)
            .await?
            .ok_or(AppError::NotFound)
    }

    /// `POST /topics/{id}/tutor-sessions`. Resumes an open exam session; otherwise
    /// finishes any other open session and creates one in the mode of §6.1.
    pub async fn open(
        &self,
        user: UserId,
        topic_id: TopicId,
        opened_from: OpenedFrom,
    ) -> Result<OpenedSession, AppError> {
        let topic = self.require_topic(user, topic_id).await?;
        if let Some(open) = self.live_session(user, topic_id).await? {
            if is_exam_session(&open) {
                return Ok(OpenedSession {
                    session: open,
                    created: false,
                });
            }
            self.finish_open(user, open).await?;
        }
        let now = now_millis(self.clock.as_ref());
        // Interview wins over everything: a topic with no confirmed mission
        // has nothing to work on yet.
        let mode_and_slot = if self.missions.current(topic_id).await?.is_none() {
            (TutorMode::Interview, None)
        } else if opened_from == OpenedFrom::Topic
            && let Some(choice) = self.surprise.pick_for_chat(user, &topic).await?
        {
            (TutorMode::Surprise, Some(choice))
        } else {
            (TutorMode::Free, None)
        };
        let (mode, choice) = mode_and_slot;
        let session = TutorSession::new(
            TutorSessionId::new(self.ids.new_id()),
            topic_id,
            mode,
            opened_from,
            now,
        )
        .map_err(rule_failure)?;
        match self.create(user, &topic, &session, choice).await {
            Ok(()) => Ok(OpenedSession {
                session,
                created: true,
            }),
            // Another request opened a session first: answer with that one. The
            // status follows what this call would have done on finding it: only
            // an exam session is resumed (200); any other one is what a
            // replacing open would have created, so it counts as created.
            Err(AppError::Conflict(ConflictReason::SessionActive)) => {
                match self.sessions.open_session(user, topic_id).await? {
                    Some(session) => Ok(OpenedSession {
                        created: !is_exam_session(&session),
                        session,
                    }),
                    None => Err(AppError::Conflict(ConflictReason::SessionActive)),
                }
            }
            Err(e) => Err(e),
        }
    }

    /// Whether the session exists and is still open (no lazy idle abandon).
    pub async fn is_open(&self, user: UserId, session: TutorSessionId) -> Result<bool, AppError> {
        Ok(self
            .sessions
            .get_session(user, session)
            .await?
            .is_some_and(|s| s.is_open()))
    }

    /// An exam session of the topic that another step opened refuses a start
    /// with `session_active`. Nothing is written besides the lazy idle abandon.
    pub async fn ensure_no_exam_session(
        &self,
        user: UserId,
        topic_id: TopicId,
    ) -> Result<(), AppError> {
        self.replaceable(user, topic_id).await.map(|_| ())
    }

    /// `POST /topics/{id}/tutor-sessions/{session_id}/abandon`. A session of
    /// another topic or user is `NotFound`; one already closed is a conflict.
    pub async fn abandon(
        &self,
        user: UserId,
        topic_id: TopicId,
        session_id: TutorSessionId,
    ) -> Result<TutorSession, AppError> {
        self.require_topic(user, topic_id).await?;
        let mut session = self
            .sessions
            .get_session(user, session_id)
            .await?
            .filter(|s| s.topic_id == topic_id)
            .ok_or(AppError::NotFound)?;
        if !session.is_open() {
            return Err(AppError::Conflict(ConflictReason::SessionClosed));
        }
        let now = now_millis(self.clock.as_ref());
        self.close(user, &mut session, Closing::Abandon, now)
            .await?;
        Ok(session)
    }

    /// The open session a start would replace. Fails with `session_active`
    /// when it is an exam session. Nothing is written here besides the lazy
    /// idle abandon: the caller finishes the returned session only after
    /// everything that can refuse the start has passed (skills.md §10: a
    /// refused start writes nothing).
    async fn replaceable(
        &self,
        user: UserId,
        topic_id: TopicId,
    ) -> Result<Option<TutorSession>, AppError> {
        match self.live_session(user, topic_id).await? {
            Some(open) if is_exam_session(&open) => {
                Err(AppError::Conflict(ConflictReason::SessionActive))
            }
            other => Ok(other),
        }
    }

    /// The open exam session that starting `step` would itself open, if there is
    /// one: the start then resumes it instead of answering `session_active`
    /// (the very press that opened it must not be refused by it). A session
    /// of another kind, branch or skill is not the step's: `None`, and the
    /// start refuses it as before. Nothing is written.
    pub async fn resumable_for(
        &self,
        user: UserId,
        topic_id: TopicId,
        kind: NextStepKind,
        branch_key: Option<&SkillKey>,
        skill_key: Option<&SkillKey>,
    ) -> Result<Option<TutorSession>, AppError> {
        let Some(open) = self.live_session(user, topic_id).await? else {
            return Ok(None);
        };
        let same = match kind {
            // The skill of a recheck session is the one of its only slot.
            NextStepKind::Recheck => match skill_key {
                Some(skill) if open.mode == TutorMode::Surprise && open.for_recheck => self
                    .sessions
                    .slots(user, open.id)
                    .await?
                    .iter()
                    .any(|s| s.plan.skill_key.as_ref() == Some(skill)),
                _ => false,
            },
            NextStepKind::Diagnostic => {
                open.mode == TutorMode::Diagnostic
                    && branch_key.is_some()
                    && open.branch_key.as_ref() == branch_key
            }
            NextStepKind::BranchAssessment => {
                open.mode == TutorMode::Assessment
                    && open.assessment_kind == Some(domain::AssessmentKind::Branch)
                    && branch_key.is_some()
                    && open.branch_key.as_ref() == branch_key
            }
            NextStepKind::FinalAssessment => {
                open.mode == TutorMode::Assessment
                    && open.assessment_kind == Some(domain::AssessmentKind::Final)
            }
            _ => false,
        };
        Ok(same.then_some(open))
    }

    /// A `diagnostic` session for the branch of the step.
    pub async fn start_diagnostic(
        &self,
        user: UserId,
        topic_id: TopicId,
        branch_key: SkillKey,
    ) -> Result<TutorSession, AppError> {
        let topic = self.require_topic(user, topic_id).await?;
        let replaced = self.replaceable(user, topic_id).await?;
        let session = TutorSession::diagnostic(
            TutorSessionId::new(self.ids.new_id()),
            topic_id,
            branch_key,
            OpenedFrom::NextStep,
            now_millis(self.clock.as_ref()),
        );
        self.finish_replaced(user, replaced).await?;
        self.create(user, &topic, &session, None).await?;
        Ok(session)
    }

    /// A surprise session `for_recheck` with its slot on the skill of the step.
    pub async fn start_recheck(
        &self,
        user: UserId,
        topic_id: TopicId,
        skill_key: &SkillKey,
    ) -> Result<TutorSession, AppError> {
        let topic = self.require_topic(user, topic_id).await?;
        let replaced = self.replaceable(user, topic_id).await?;
        // The step named the skill; it can only be gone if it was retired
        // since, which makes the request stale.
        let choice = self
            .surprise
            .choice_of_skill(user, &topic, skill_key)
            .await?
            .ok_or(AppError::Conflict(ConflictReason::NotNextStep))?;
        let session = TutorSession::new(
            TutorSessionId::new(self.ids.new_id()),
            topic_id,
            TutorMode::Surprise,
            OpenedFrom::NextStep,
            now_millis(self.clock.as_ref()),
        )
        .and_then(TutorSession::for_recheck)
        .map_err(rule_failure)?;
        self.finish_replaced(user, replaced).await?;
        self.create(user, &topic, &session, Some(choice)).await?;
        Ok(session)
    }

    async fn finish_replaced(
        &self,
        user: UserId,
        replaced: Option<TutorSession>,
    ) -> Result<(), AppError> {
        match replaced {
            Some(open) => self.finish_open(user, open).await,
            None => Ok(()),
        }
    }

    /// Stores the session and, for a surprise one, its single slot. A lost
    /// race on the one-open-session rule is `session_active`. The two writes are
    /// separate: if the slot fails the session is abandoned, so the topic is
    /// not left with a surprise session that has nothing to ask.
    async fn create(
        &self,
        user: UserId,
        topic: &Topic,
        session: &TutorSession,
        choice: Option<SurpriseChoice>,
    ) -> Result<(), AppError> {
        self.sessions
            .create_session(user, session)
            .await
            .map_err(|e| match e {
                RepositoryError::Conflict => AppError::Conflict(ConflictReason::SessionActive),
                RepositoryError::MissingParent => AppError::NotFound,
                other => other.into(),
            })?;
        let Some(choice) = choice else {
            self.publish(session);
            return Ok(());
        };
        if let Err(e) = self
            .create_surprise_slot(user, topic, session, choice)
            .await
        {
            let mut failed = session.clone();
            let now = now_millis(self.clock.as_ref());
            if let Err(close) = self.close(user, &mut failed, Closing::Abandon, now).await {
                tracing::error!(error = %close, "cannot abandon a session whose slot failed");
            }
            return Err(e);
        }
        self.publish(session);
        Ok(())
    }

    async fn create_surprise_slot(
        &self,
        user: UserId,
        topic: &Topic,
        session: &TutorSession,
        choice: SurpriseChoice,
    ) -> Result<(), AppError> {
        let description = self
            .skills
            .branches(user, topic.id)
            .await?
            .into_iter()
            .flat_map(|b| b.skills)
            .find(|s| s.key == choice.skill_key)
            .map_or_else(String::new, |s| s.description);
        let plan = SlotPlan {
            kind: SlotKind::Surprise,
            rubric: Some(surprise_rubric(&description, choice.probe)),
            skill_key: Some(choice.skill_key),
            difficulty: None,
            probe: choice.probe,
            prepared_text: None,
            rubric_points: Vec::new(),
        };
        let slot = Slot::new(
            SlotId::new(self.ids.new_id()),
            session.id,
            0,
            plan,
            now_millis(self.clock.as_ref()),
        )
        .map_err(rule_failure)?;
        self.sessions.create_slot(user, &slot).await?;
        Ok(())
    }

    /// Finishes a free, interview or plain surprise session that another
    /// start replaces. Its result is empty: nothing was assessed. A session
    /// that closed meanwhile (an abandon, the idle sweep, another start) is
    /// as good as finished: the caller wanted it closed.
    async fn finish_open(&self, user: UserId, mut session: TutorSession) -> Result<(), AppError> {
        let now = now_millis(self.clock.as_ref());
        match self.close(user, &mut session, Closing::Finish, now).await {
            Err(AppError::Conflict(ConflictReason::SessionClosed)) => Ok(()),
            other => other,
        }
    }

    /// Closes the session. A slot still `open` (asked of no one, or not answered)
    /// becomes `void`; a `pending` one is left to the `tutor_grading` job, which
    /// is queued here once the session is closed (every way to close one ends
    /// in this function: finish, abandon, idle abandon, replace).
    async fn close(
        &self,
        user: UserId,
        session: &mut TutorSession,
        how: Closing,
        now: OffsetDateTime,
    ) -> Result<(), AppError> {
        let mut pending = 0_usize;
        for mut slot in self.sessions.slots(user, session.id).await? {
            if slot.status == SlotStatus::Open {
                slot.void_unanswered().map_err(rule_failure)?;
                self.sessions
                    .update_slot(user, &slot)
                    .await
                    .map_err(closed)?;
            } else if slot.status == SlotStatus::Pending
                && (slot.plan.skill_key.is_some() || slot.plan.kind == SlotKind::Integrated)
            {
                // Only a slot the job can grade counts: one with a skill, or
                // the integrated problem (graded from its rubric points).
                pending += 1;
            }
        }
        match how {
            Closing::Finish => session.finish(
                SessionResult {
                    passed: None,
                    level_changes: Vec::new(),
                    pending_count: 0,
                },
                now,
            ),
            Closing::FinishWith(result) => session.finish(result, now),
            Closing::Abandon => session.abandon(None, now),
        }
        .map_err(rule_failure)?;
        self.sessions
            .update_session(user, session)
            .await
            .map_err(closed)?;
        self.publish(session);
        if pending > 0 {
            self.queue_grading(session.topic_id).await;
        }
        Ok(())
    }

    /// Queues the `tutor_grading` job of the topic (idempotent: an active one
    /// picks the new work up). The close already happened, so a failure is
    /// logged and never fails it; the next close of a session of the topic
    /// queues the job again.
    async fn queue_grading(&self, topic: TopicId) {
        if let Err(e) = self
            .jobs
            .enqueue_pending(topic, domain::JobKind::TutorGrading)
            .await
        {
            tracing::error!(topic_id = %topic, error = %e, "cannot queue the tutor grading job");
        }
    }

    /// Finishes an open session with a result decided by the caller (the end of
    /// a recheck surprise session, `chat.md` §6.1). A session that is already
    /// closed is left alone: a retried call finds the work done.
    pub async fn finish_with(
        &self,
        user: UserId,
        session: TutorSessionId,
        result: SessionResult,
    ) -> Result<(), AppError> {
        let Some(mut session) = self.sessions.get_session(user, session).await? else {
            return Err(AppError::NotFound);
        };
        if !session.is_open() {
            return Ok(());
        }
        let now = now_millis(self.clock.as_ref());
        match self
            .close(user, &mut session, Closing::FinishWith(result), now)
            .await
        {
            Err(AppError::Conflict(ConflictReason::SessionClosed)) => Ok(()),
            other => other,
        }
    }

    /// The hook of the grading of a recheck surprise session (`chat.md` §6.1):
    /// call it after a slot of the session settles, with the level change the
    /// call that graded it caused (`None` when it caused none, or for a loser
    /// or a replay). `SlotGrading::grade_slot` calls it, so the `tutor_grading`
    /// job (stage 5) gets it by grading through the same function.
    ///
    /// - An open session whose slots are all closed finishes with the result
    ///   of the slots: `pending_count` is the slots still `pending`.
    /// - A finished session gets its `result` updated when a slot was graded
    ///   after it finished: the change is added, `pending_count` is
    ///   recomputed, and `session_updated` is emitted. Nothing is written, and
    ///   nothing emitted, when the result would not change. It is also the
    ///   case of a change handed to a session that another call finished first.
    ///
    /// Any other session (not a recheck, abandoned) is left alone.
    pub async fn settle_recheck(
        &self,
        user: UserId,
        session_id: TutorSessionId,
        level_change: Option<LevelChange>,
    ) -> Result<(), AppError> {
        let Some(session) = self.sessions.get_session(user, session_id).await? else {
            return Err(AppError::NotFound);
        };
        if !session.for_recheck {
            return Ok(());
        }
        match session.status {
            TutorSessionStatus::Preparing | TutorSessionStatus::Active => {
                let slots = self.sessions.slots(user, session_id).await?;
                if slots.iter().any(|s| s.status == SlotStatus::Open) {
                    return Ok(());
                }
                let pending = slots
                    .iter()
                    .filter(|s| s.status == SlotStatus::Pending)
                    .count();
                let result = SessionResult {
                    passed: None,
                    level_changes: level_change.iter().cloned().collect(),
                    pending_count: u32::try_from(pending).unwrap_or(u32::MAX),
                };
                self.finish_with(user, session_id, result).await?;
                // `finish_with` leaves a session that is already closed alone,
                // so when another call finished it first (with a result that
                // may lack this change) the change is added to what is stored.
                if level_change.is_some() {
                    self.update_finished(user, session_id, level_change).await?;
                }
                Ok(())
            }
            TutorSessionStatus::Finished => {
                self.update_finished(user, session_id, level_change).await
            }
            TutorSessionStatus::Abandoned => Ok(()),
        }
    }

    /// The finished recheck session gets its `result` updated: the change is
    /// added, `pending_count` recomputed, and `session_updated` emitted. Nothing
    /// is written, and nothing emitted, when the result would not change; a
    /// session that is not finished (any more) is left alone.
    async fn update_finished(
        &self,
        user: UserId,
        session_id: TutorSessionId,
        level_change: Option<LevelChange>,
    ) -> Result<(), AppError> {
        let Some(mut session) = self.sessions.get_session(user, session_id).await? else {
            return Err(AppError::NotFound);
        };
        if session.status != TutorSessionStatus::Finished {
            return Ok(());
        }
        let slots = self.sessions.slots(user, session_id).await?;
        let pending = slots
            .iter()
            .filter(|s| s.status == SlotStatus::Pending)
            .count();
        let mut result = session.result.clone().unwrap_or(SessionResult {
            passed: None,
            level_changes: Vec::new(),
            pending_count: 0,
        });
        // Only adds: a call with no change never clears a recorded one.
        if let Some(change) = level_change
            && !result.level_changes.contains(&change)
        {
            result.level_changes.push(change);
        }
        result.pending_count = u32::try_from(pending).unwrap_or(u32::MAX);
        if session.result.as_ref() == Some(&result) {
            return Ok(());
        }
        match self
            .sessions
            .update_finished_result(user, session_id, &result)
            .await
        {
            Ok(()) => {}
            // Not a finished recheck any more: nothing to update.
            Err(RepositoryError::Conflict) => return Ok(()),
            Err(e) => return Err(e.into()),
        }
        session.result = Some(result);
        self.publish(&session);
        Ok(())
    }

    /// The result of an assessment session from its slots as they are now:
    /// `passed` (`None` while undecided), the level changes its evidence made
    /// and the slots still `pending`.
    async fn assessment_result(
        &self,
        user: UserId,
        session: &TutorSession,
        slots: &[Slot],
    ) -> Result<(SessionResult, AssessmentStatus), AppError> {
        let outcome = domain::chat_assessment_outcome(slots);
        let mut level_changes = Vec::new();
        for key in &session.plan {
            let rows = self
                .evidence
                .list_for_skill(user, session.topic_id, key)
                .await?;
            // The evidence of this session only, oldest first: the net move of
            // the skill across the whole assessment.
            let mine: Vec<_> = rows
                .iter()
                .filter(|r| {
                    r.evidence.session.as_ref().is_some_and(|s| {
                        s.kind == SessionKind::Chat && s.id == session.id.as_uuid()
                    })
                })
                .collect();
            if let (Some(first), Some(last)) = (mine.first(), mine.last())
                && first.level_before != last.level_after
            {
                level_changes.push(LevelChange {
                    skill_key: key.clone(),
                    from: first.level_before,
                    to: last.level_after,
                });
            }
        }
        let status = outcome.result.status;
        Ok((
            SessionResult {
                passed: domain::outcome_passed(status),
                level_changes,
                pending_count: outcome.pending_count,
            },
            status,
        ))
    }

    /// A passed branch assessment makes its branch `passed`, for good
    /// (`skills.md` §4), as the lesson one does. Safe to repeat.
    async fn mark_branch_passed(
        &self,
        user: UserId,
        session: &TutorSession,
        status: AssessmentStatus,
    ) -> Result<(), AppError> {
        if status != AssessmentStatus::Passed
            || session.assessment_kind != Some(domain::AssessmentKind::Branch)
        {
            return Ok(());
        }
        let Some(branch) = &session.branch_key else {
            return Ok(());
        };
        match self
            .skills
            .set_branch_status(user, session.topic_id, branch, domain::BranchStatus::Passed)
            .await
        {
            Ok(()) | Err(RepositoryError::NotFound) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    /// Finishes an assessment session whose plan is exhausted (`chat.md` §6.1):
    /// its `result` is computed from the slots, a slot still `open` counting as
    /// failed (it is voided by the close), and a passed branch is marked. A
    /// session already closed is left alone, so a retried call finds the work
    /// done.
    pub async fn finish_assessment(
        &self,
        user: UserId,
        session_id: TutorSessionId,
    ) -> Result<(), AppError> {
        let Some(mut session) = self.sessions.get_session(user, session_id).await? else {
            return Err(AppError::NotFound);
        };
        if session.mode != TutorMode::Assessment || !session.is_open() {
            return Ok(());
        }
        let slots = self.sessions.slots(user, session_id).await?;
        let (result, status) = self.assessment_result(user, &session, &slots).await?;
        let now = now_millis(self.clock.as_ref());
        match self
            .close(user, &mut session, Closing::FinishWith(result), now)
            .await
        {
            Ok(()) => {}
            Err(AppError::Conflict(ConflictReason::SessionClosed)) => return Ok(()),
            Err(e) => return Err(e),
        }
        self.mark_branch_passed(user, &session, status).await?;
        // A slot graded between the read and the close found the session still
        // open and left the result to this call: read it again.
        self.settle_assessment(user, session_id).await
    }

    /// The hook of a slot settled after its assessment session finished
    /// (`chat.md` §6.1, §6.5): the result is computed again from the slots, and
    /// stored with `session_updated` only when it changed. `finished_at` stays,
    /// so a failure found late starts the cooldown from the finish. An open
    /// session is left to its own finish; any other session is not an
    /// assessment.
    pub async fn settle_assessment(
        &self,
        user: UserId,
        session_id: TutorSessionId,
    ) -> Result<(), AppError> {
        let Some(mut session) = self.sessions.get_session(user, session_id).await? else {
            return Err(AppError::NotFound);
        };
        if session.mode != TutorMode::Assessment || session.status != TutorSessionStatus::Finished {
            return Ok(());
        }
        let slots = self.sessions.slots(user, session_id).await?;
        let (result, status) = self.assessment_result(user, &session, &slots).await?;
        if session.result.as_ref() != Some(&result) {
            match self
                .sessions
                .update_finished_result(user, session_id, &result)
                .await
            {
                Ok(()) => {}
                Err(RepositoryError::Conflict) => return Ok(()),
                Err(e) => return Err(e.into()),
            }
            session.result = Some(result);
            self.publish(&session);
        }
        self.mark_branch_passed(user, &session, status).await
    }

    /// Records a message of the session, so the idle clock restarts. A
    /// failure is logged, never returned: the message is already stored.
    pub async fn touch(&self, user: UserId, session: TutorSessionId) {
        let now = now_millis(self.clock.as_ref());
        match self.sessions.touch_session(user, session, now).await {
            // A conflict means it closed meanwhile: no idle clock left to restart.
            Ok(()) | Err(RepositoryError::Conflict) => {}
            Err(e) => {
                tracing::warn!(error = %e, "cannot record the time of a tutor session message");
            }
        }
    }
}

/// Tries of the slot race of `open_or_next_assessment_slot`, as in the diagnostic.
const MAX_TRIES: usize = 3;

/// A final assessment is active but its problem was never stored: the
/// repository promises both happen in one write, so this is a defect.
#[derive(Debug, thiserror::Error)]
#[error("an active final assessment has no integrated problem")]
struct MissingProblem;

/// The plan of a branch assessment: the branch's `active` skills, in position
/// order (`chat.md` §6.2). `None` when the branch is not in the tree.
#[must_use]
pub fn branch_assessment_plan(
    branches: &[SkillBranch],
    branch: &SkillKey,
) -> Option<Vec<SkillKey>> {
    let branch = branches.iter().find(|b| &b.key == branch)?;
    Some(
        branch
            .skills
            .iter()
            .filter(|s| s.status == SkillStatus::Active)
            .map(|s| s.key.clone())
            .collect(),
    )
}

/// The plan of a final assessment: the weakest active skill of each branch, in
/// branch order. The `integrated` slot comes after it and is not listed.
#[must_use]
pub fn final_assessment_plan(branches: &[SkillBranch]) -> Vec<SkillKey> {
    domain::weakest_per_branch(branches)
        .into_iter()
        .map(|(_, skill)| skill)
        .collect()
}

impl TutorSessionService {
    /// A `final` assessment session in chat, `preparing` until its
    /// `assessment_preparation` job succeeds (`chat.md` §6.1, `jobs.md` §2).
    /// Nothing is written when the owner has no usable key (the job could not
    /// run) or when the topic already has an active preparation job: the
    /// refusal comes before the session exists, like the other starts.
    pub async fn start_final_assessment(
        &self,
        user: UserId,
        topic_id: TopicId,
    ) -> Result<TutorSession, AppError> {
        let topic = self.require_topic(user, topic_id).await?;
        let replaced = self.replaceable(user, topic_id).await?;
        self.jobs.ensure_llm_key(user).await?;
        let plan = final_assessment_plan(&self.skills.branches(user, topic_id).await?);
        if plan.is_empty() {
            return Err(AppError::Conflict(ConflictReason::NoActiveSkills));
        }
        // An earlier start that was abandoned while preparing leaves its job
        // running: there is no job cancel, and the job builds the problem from
        // topic data and finds the session by topic, so the new session adopts
        // it instead of enqueueing a second one (one active job per kind).
        // Known accepted race: a job that already decided no session is waiting
        // can still end `succeeded` after the adoption; the session then stays
        // `preparing` until it is abandoned or idles out after 24 h.
        let adopted = self
            .jobs
            .latest(topic_id, domain::JobKind::AssessmentPreparation)
            .await?
            .filter(|j| j.status.is_active());
        let job = adopted.clone().unwrap_or_else(|| {
            self.jobs
                .new_job(topic_id, domain::JobKind::AssessmentPreparation)
        });
        let session = TutorSession::assessment(
            TutorSessionId::new(self.ids.new_id()),
            topic_id,
            domain::AssessmentKind::Final,
            None,
            OpenedFrom::NextStep,
            true,
            now_millis(self.clock.as_ref()),
        )
        .and_then(|s| s.with_plan(plan))
        // The job id is chosen before the session is stored, so the session
        // carries it from its first write and `session_updated` includes it.
        .and_then(|s| s.with_preparation_job(job.id))
        .map_err(rule_failure)?;
        self.finish_replaced(user, replaced).await?;
        self.create(user, &topic, &session, None).await?;
        // The job finds the session by the topic, so it is queued only now that
        // the session is stored. A refusal (an earlier preparation job still
        // active, a failed write) must not leave a session no job will open.
        let enqueued = if adopted.is_some() {
            Ok(job)
        } else {
            self.jobs.enqueue_new(user, job).await
        };
        if let Err(e) = enqueued {
            let mut failed = session.clone();
            // The job was never stored: the abandoned session must not point at it.
            failed.preparation_job_id = None;
            let now = now_millis(self.clock.as_ref());
            if let Err(close) = self.close(user, &mut failed, Closing::Abandon, now).await {
                tracing::error!(error = %close, "cannot abandon a session whose job was refused");
            }
            // A concurrent start won the one-active-job race: that start owns
            // the topic's session now (skills.md §10).
            return Err(match e {
                AppError::Conflict(ConflictReason::JobActive) => {
                    AppError::Conflict(ConflictReason::SessionActive)
                }
                other => other,
            });
        }
        Ok(session)
    }

    /// A `branch` assessment session in chat: `active` at once, with one slot
    /// per active skill of the branch and no preparation job (`chat.md` §6.2).
    /// A branch that is not in the tree or has no active skill has nothing to
    /// ask: `no_active_skills`, and nothing is written.
    pub async fn start_branch_assessment(
        &self,
        user: UserId,
        topic_id: TopicId,
        branch_key: SkillKey,
    ) -> Result<TutorSession, AppError> {
        let topic = self.require_topic(user, topic_id).await?;
        let replaced = self.replaceable(user, topic_id).await?;
        let plan =
            branch_assessment_plan(&self.skills.branches(user, topic_id).await?, &branch_key)
                .filter(|plan| !plan.is_empty())
                .ok_or(AppError::Conflict(ConflictReason::NoActiveSkills))?;
        let session = TutorSession::assessment(
            TutorSessionId::new(self.ids.new_id()),
            topic_id,
            domain::AssessmentKind::Branch,
            Some(branch_key),
            OpenedFrom::NextStep,
            false,
            now_millis(self.clock.as_ref()),
        )
        .and_then(|s| s.with_plan(plan))
        .map_err(rule_failure)?;
        self.finish_replaced(user, replaced).await?;
        self.create(user, &topic, &session, None).await?;
        Ok(session)
    }

    /// The topic's `preparing` final-assessment session, if it has one.
    pub async fn preparing_final(
        &self,
        user: UserId,
        topic_id: TopicId,
    ) -> Result<Option<TutorSession>, AppError> {
        Ok(self.live_session(user, topic_id).await?.filter(|s| {
            s.status == TutorSessionStatus::Preparing
                && s.assessment_kind == Some(domain::AssessmentKind::Final)
        }))
    }

    /// The preparation job succeeded: stores the problem and the session goes
    /// `preparing` -> `active` in one write. The `integrated` slot is made on
    /// its turn, after the skill slots (`chat.md` §6.2). A session that is not
    /// `preparing` any more (abandoned meanwhile, or activated by another run)
    /// is left alone and it is not an error: the job's work found nobody
    /// waiting.
    pub async fn finish_preparation(
        &self,
        user: UserId,
        topic_id: TopicId,
        problem: &IntegratedProblem,
    ) -> Result<(), AppError> {
        let Some(mut session) = self.preparing_final(user, topic_id).await? else {
            return Ok(());
        };
        // Activation counts as activity: a job retried near the 24 h idle mark
        // must not leave the session idle right away.
        let now = now_millis(self.clock.as_ref());
        match self
            .sessions
            .activate_with_problem(user, session.id, problem, now)
            .await
        {
            Ok(()) => {}
            // Closed between the read and the write: the same as not finding it.
            Err(RepositoryError::Conflict | RepositoryError::NotFound) => {
                tracing::info!(session_id = %session.id, "the assessment was closed before its problem was stored");
                return Ok(());
            }
            Err(e) => return Err(e.into()),
        }
        session.activate(now).map_err(rule_failure)?;
        self.publish(&session);
        Ok(())
    }

    /// The open slot of an assessment session or, when there is none, the next
    /// one of its plan, made now (`chat.md` §6.2: slots are made one per
    /// `next_question`). `None` when the plan is exhausted.
    pub async fn open_or_next_assessment_slot(
        &self,
        user: UserId,
        session: &TutorSession,
    ) -> Result<Option<Slot>, AppError> {
        for _ in 0..MAX_TRIES {
            if let Some(open) = self.sessions.open_slot(user, session.id).await? {
                return Ok(Some(open));
            }
            let slots = self.sessions.slots(user, session.id).await?;
            let Some(plan) = self
                .assessment_slot_plan(user, session, slots.len())
                .await?
            else {
                return Ok(None);
            };
            let slot = Slot::new(
                SlotId::new(self.ids.new_id()),
                session.id,
                u32::try_from(slots.len()).unwrap_or(u32::MAX),
                plan,
                now_millis(self.clock.as_ref()),
            )
            .map_err(rule_failure)?;
            match self.sessions.create_slot(user, &slot).await {
                Ok(()) => return Ok(Some(slot)),
                // Another call handed out a question first: read again.
                Err(RepositoryError::Conflict | RepositoryError::Duplicate) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Err(AppError::Conflict(ConflictReason::SessionClosed))
    }

    /// What the slot at `index` of the session's plan asks, or `None` past it.
    async fn assessment_slot_plan(
        &self,
        user: UserId,
        session: &TutorSession,
        index: usize,
    ) -> Result<Option<SlotPlan>, AppError> {
        if let Some(key) = session.plan.get(index) {
            let kind = if session.assessment_kind == Some(domain::AssessmentKind::Branch) {
                SlotKind::Branch
            } else {
                SlotKind::FinalSkill
            };
            let description = self
                .skills
                .branches(user, session.topic_id)
                .await?
                .into_iter()
                .flat_map(|b| b.skills)
                .find(|s| &s.key == key)
                .map_or_else(String::new, |s| s.description);
            return Ok(Some(SlotPlan {
                kind,
                skill_key: Some(key.clone()),
                difficulty: None,
                probe: Probe::Standard,
                prepared_text: None,
                rubric: Some(surprise_rubric(&description, Probe::Standard)),
                rubric_points: Vec::new(),
            }));
        }
        if index != session.plan.len()
            || session.assessment_kind != Some(domain::AssessmentKind::Final)
        {
            return Ok(None);
        }
        let problem = self
            .sessions
            .integrated_problem(user, session.id)
            .await?
            .ok_or_else(|| AppError::Storage(Box::new(MissingProblem)))?;
        Ok(Some(SlotPlan {
            kind: SlotKind::Integrated,
            skill_key: None,
            difficulty: None,
            probe: Probe::Standard,
            prepared_text: Some(problem.text),
            rubric: None,
            rubric_points: problem.points,
        }))
    }
}

#[derive(Clone)]
enum Closing {
    Finish,
    FinishWith(SessionResult),
    Abandon,
}

/// A write refused because the session or slot is no longer open: it was
/// closed by a concurrent request.
fn closed(e: RepositoryError) -> AppError {
    match e {
        RepositoryError::Conflict => AppError::Conflict(ConflictReason::SessionClosed),
        other => other.into(),
    }
}

/// A domain rule that cannot fail with the values built here is a defect.
fn rule_failure(e: TutorRuleError) -> AppError {
    AppError::Storage(Box::new(e))
}
