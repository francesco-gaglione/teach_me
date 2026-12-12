//! Starting the next step (`POST /topics/{id}/next-step/start`,
//! `docs/contracts/skills.md` §10): the checks in the contract's order, then
//! the action. Every startable kind begins a `lesson_generation` job with
//! `via = lesson`; with `via = chat` the diagnostic and the recheck open a
//! Tutor session, and so do the branch and final assessments (issue #40).

use std::sync::Arc;

use domain::{
    CheckVia, Clock, FinalAvailability, IssueKind, Job, LessonKind, LessonSpec, NextStepKind,
    RequestedAction, SkillRepository, SkillStatus, SkillsState, TopicId, TopicMode,
    TopicRepository, TutorSession, UserId, ValidationIssue, check_action, final_availability,
};

use crate::chat::ChatService;
use crate::error::{AppError, ConflictReason};
use crate::lessons::LessonService;
use crate::next_step::NextStepService;
use crate::tutor_sessions::TutorSessionService;

/// What a successful `start` began.
#[derive(Debug, Clone)]
pub enum StartOutcome {
    /// A `lesson_generation` job (`202 {"via": "lesson", "job"}`).
    Lesson(Job),
    /// A Tutor session opened for the step (`201 {"via": "chat", "session"}`).
    Chat(TutorSession),
    /// The open exam session this same step would open, answered as it is
    /// (`200`, same body): the press that opened it, repeated, resumes it.
    ChatResumed(TutorSession),
}

pub struct StepStarter {
    steps: Arc<NextStepService>,
    lessons: Arc<LessonService>,
    topics: Arc<dyn TopicRepository>,
    skills: Arc<dyn SkillRepository>,
    sessions: Arc<TutorSessionService>,
    clock: Arc<dyn Clock>,
    /// Asks the opening question of a recheck session. Without it the session
    /// opens silent and waits for the learner (a wiring without a chat).
    chat: Option<Arc<ChatService>>,
}

impl StepStarter {
    #[must_use]
    pub fn new(
        steps: Arc<NextStepService>,
        lessons: Arc<LessonService>,
        topics: Arc<dyn TopicRepository>,
        skills: Arc<dyn SkillRepository>,
        sessions: Arc<TutorSessionService>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            steps,
            lessons,
            topics,
            skills,
            sessions,
            clock,
            chat: None,
        }
    }

    /// The chat that stores and generates the opening turn of a recheck.
    #[must_use]
    pub fn with_chat(mut self, chat: Arc<ChatService>) -> Self {
        self.chat = Some(chat);
        self
    }

    /// Runs the checks of §10 in order; the first one that fails answers.
    pub async fn start(
        &self,
        user: UserId,
        topic_id: TopicId,
        action: RequestedAction,
    ) -> Result<StartOutcome, AppError> {
        // 1. A kind that is never startable.
        if !action.kind.is_startable() {
            return Err(AppError::validation(ValidationIssue::new(
                "kind",
                IssueKind::Invalid,
            )));
        }
        // 2. `compute` answers `NoActiveSkills` (and not found) first.
        let computed = self.steps.compute(user, topic_id).await?;
        let (topic, step) = (computed.topic, computed.step);

        if topic.tutoring_mode == TopicMode::Standard {
            // `compute` reads no skills in standard mode, so check 2 is made here.
            let branches = self.skills.branches(user, topic_id).await?;
            if topic.skills_state == SkillsState::Confirmed
                && !branches
                    .iter()
                    .flat_map(|b| &b.skills)
                    .any(|s| s.status == SkillStatus::Active)
            {
                return Err(AppError::Conflict(ConflictReason::NoActiveSkills));
            }
            // 3. Standard mode has no path: only an unlocked final assessment.
            if action.kind != NextStepKind::FinalAssessment {
                return Err(AppError::Conflict(ConflictReason::AssessmentLocked));
            }
            let failed = self.steps.failed_assessments(user, topic_id).await?;
            let availability = final_availability(
                topic.tutoring_mode,
                topic.skills_state == SkillsState::Confirmed,
                &branches,
                topic.target_level,
                &failed,
                self.clock.now(),
            );
            if availability != FinalAvailability::Available {
                return Err(AppError::Conflict(ConflictReason::AssessmentLocked));
            }
            // 5. Standard mode has no step to carry the lesson: resume it.
            if self
                .steps
                .has_open_lesson(topic_id, LessonKind::FinalAssessment)
                .await?
            {
                return Err(AppError::Conflict(ConflictReason::StepInProgress));
            }
        } else {
            // 3. Socratic, chat only (§10 check 3): a locked assessment or one in
            // cooldown. A lesson start keeps check 4's `not_next_step`.
            if action.via == Some(CheckVia::Chat)
                && self.assessment_locked(user, &topic, &action).await?
            {
                return Err(AppError::Conflict(ConflictReason::AssessmentLocked));
            }
            // 4. Socratic: the kind and the mode must be the step's.
            check_action(topic.tutoring_mode, &step, &action)
                .map_err(|_| AppError::Conflict(ConflictReason::NotNextStep))?;
            // The `job_id` half is unreachable today (a wait step is refused at
            // check 1/4); the unique active-job constraint covers a double start.
            // 5. Resuming is the app's job (`lesson_id` / `job_id`), not `start`'s.
            if step.lesson_id.is_some() || step.job_id.is_some() {
                return Err(AppError::Conflict(ConflictReason::StepInProgress));
            }
        }
        // 6. Temporary: a recheck is a chat-only step. A missing `via` means
        // lesson.
        let chat = action.via == Some(CheckVia::Chat);
        if chat
            && matches!(
                action.kind,
                NextStepKind::Diagnostic
                    | NextStepKind::Recheck
                    | NextStepKind::BranchAssessment
                    | NextStepKind::FinalAssessment
            )
        {
            // Every refusal (an exam session already open, a skill gone) comes
            // from the start itself, before it writes anything: `last_check_via`
            // is saved only once the session exists (§10: a refused start
            // writes nothing).
            let session = match self.open_or_resume(user, topic_id, &action, &step).await? {
                Opened::Created(session) => session,
                Opened::Resumed(open) => return Ok(StartOutcome::ChatResumed(open)),
            };
            // If the opener insert loses to a concurrent turn, the non-exam
            // session that the start replaced stays finished: a narrow race
            // we accept, the new session being abandoned.
            // Only the press that created the recheck session asks its
            // question: a resume never writes a message (skills.md §10).
            if action.kind == NextStepKind::Recheck {
                self.open_recheck_turn(user, topic_id, &session).await?;
            }
            // The session is already there: failing now would answer a 500 for
            // something that happened, so a failed save is only logged.
            if let Err(e) = self
                .topics
                .update_last_check_via(user, topic_id, CheckVia::Chat)
                .await
            {
                tracing::warn!(error = %e, "cannot save last_check_via after starting a session");
            }
            return Ok(StartOutcome::Chat(session));
        }
        if chat || action.kind == NextStepKind::Recheck {
            // A chat start of any other kind is not offered by the step.
            return Err(AppError::NotImplemented);
        }
        // The branch is the step's, never the client's: standard mode skips
        // `check_action`, and its final assessment has no branch.
        let branch_key = match topic.tutoring_mode {
            TopicMode::Socratic => step.branch_key,
            TopicMode::Standard => None,
        };
        let spec = LessonSpec::new(lesson_kind(action.kind), branch_key)
            .map_err(|_| AppError::Conflict(ConflictReason::NotNextStep))?;
        // 7. The choice is saved first: a failed write must not leave a
        // running job behind a 500.
        self.topics
            .update_last_check_via(user, topic_id, CheckVia::Lesson)
            .await?;
        let job = self
            .lessons
            .request_generation_for(user, topic_id, spec)
            .await?;
        Ok(StartOutcome::Lesson(job))
    }
}

impl StepStarter {
    /// The Tutor's first turn of a new recheck session. When it cannot be
    /// stored the session is abandoned: `abandon` voids the open slot and
    /// closes with `result = None`, so no outcome and no evidence is recorded.
    async fn open_recheck_turn(
        &self,
        user: UserId,
        topic_id: TopicId,
        session: &TutorSession,
    ) -> Result<(), AppError> {
        let Some(chat) = &self.chat else {
            return Ok(());
        };
        if let Err(e) = chat.open_session_turn(user, topic_id, session).await {
            if let Err(close) = self.sessions.abandon(user, topic_id, session.id).await {
                tracing::error!(error = %close, "cannot abandon the session whose opening failed");
            }
            return Err(e);
        }
        Ok(())
    }
}

enum Opened {
    Created(TutorSession),
    Resumed(TutorSession),
}

impl StepStarter {
    /// The exam session this step itself opened is resumed, not refused, and
    /// nothing is written (`last_check_via` is already chat). The same holds
    /// for a double tap whose other request created the session between our
    /// read and our insert: the loser of that race resumes it when it is this
    /// step's. Another step's session stays `session_active`.
    async fn open_or_resume(
        &self,
        user: UserId,
        topic_id: TopicId,
        action: &RequestedAction,
        step: &domain::NextStep,
    ) -> Result<Opened, AppError> {
        if let Some(open) = self.resumable(user, topic_id, action, step).await? {
            return Ok(Opened::Resumed(open));
        }
        // Refuse before anything is written: a recheck opens with a Tutor turn,
        // which needs a key and no turn in progress. After the exam-session
        // check, so another open exam session answers `session_active` first
        // (skills.md §10).
        if action.kind == NextStepKind::Recheck
            && let Some(chat) = &self.chat
        {
            self.sessions.ensure_no_exam_session(user, topic_id).await?;
            chat.check_can_open_session_turn(user, topic_id).await?;
        }
        match self.open_session(user, topic_id, action, step).await {
            Ok(session) => Ok(Opened::Created(session)),
            Err(AppError::Conflict(ConflictReason::SessionActive)) => {
                match self.resumable(user, topic_id, action, step).await? {
                    Some(open) => Ok(Opened::Resumed(open)),
                    None => Err(AppError::Conflict(ConflictReason::SessionActive)),
                }
            }
            Err(e) => Err(e),
        }
    }

    /// The open exam session that this step would itself open.
    async fn resumable(
        &self,
        user: UserId,
        topic_id: TopicId,
        action: &RequestedAction,
        step: &domain::NextStep,
    ) -> Result<Option<TutorSession>, AppError> {
        self.sessions
            .resumable_for(
                user,
                topic_id,
                action.kind,
                step.branch_key.as_ref(),
                step.skill_key.as_ref(),
            )
            .await
    }

    /// Opens the Tutor session of a chat start.
    async fn open_session(
        &self,
        user: UserId,
        topic_id: TopicId,
        action: &RequestedAction,
        step: &domain::NextStep,
    ) -> Result<TutorSession, AppError> {
        match (
            action.kind,
            step.skill_key.as_ref(),
            step.branch_key.as_ref(),
        ) {
            (NextStepKind::Recheck, Some(skill), _) => {
                self.sessions.start_recheck(user, topic_id, skill).await
            }
            (NextStepKind::Diagnostic, _, Some(branch)) => {
                self.sessions
                    .start_diagnostic(user, topic_id, branch.clone())
                    .await
            }
            (NextStepKind::BranchAssessment, _, Some(branch)) => {
                self.sessions
                    .start_branch_assessment(user, topic_id, branch.clone())
                    .await
            }
            (NextStepKind::FinalAssessment, _, _) => {
                self.sessions.start_final_assessment(user, topic_id).await
            }
            // `check_action` matched the step, which always names them.
            _ => Err(AppError::Conflict(ConflictReason::NotNextStep)),
        }
    }
}

impl StepStarter {
    /// Check 3 in socratic mode: the assessment asked for is locked (skills
    /// not at target, a branch not passed, a diagnosis pending) or cooling down.
    /// Any other kind, or a branch the topic does not have, is check 4's.
    async fn assessment_locked(
        &self,
        user: UserId,
        topic: &domain::Topic,
        action: &RequestedAction,
    ) -> Result<bool, AppError> {
        if !matches!(
            action.kind,
            NextStepKind::BranchAssessment | NextStepKind::FinalAssessment
        ) {
            return Ok(false);
        }
        let branches = self.skills.branches(user, topic.id).await?;
        let failed = self.steps.failed_assessments(user, topic.id).await?;
        let now = self.clock.now();
        if action.kind == NextStepKind::FinalAssessment {
            return Ok(final_availability(
                topic.tutoring_mode,
                topic.skills_state == SkillsState::Confirmed,
                &branches,
                topic.target_level,
                &failed,
                now,
            ) != FinalAvailability::Available);
        }
        let Some(branch) = action
            .branch_key
            .as_ref()
            .and_then(|key| branches.iter().find(|b| &b.key == key))
        else {
            return Ok(false);
        };
        let skills: Vec<_> = branch
            .skills
            .iter()
            .filter(|s| s.status == SkillStatus::Active)
            .cloned()
            .collect();
        if skills.is_empty() {
            return Ok(false);
        }
        let diagnosis_pending = (matches!(
            branch.status,
            domain::BranchStatus::NotStarted | domain::BranchStatus::Diagnosing
        ) || skills.iter().any(|s| s.estimated))
            && branch.status != domain::BranchStatus::Passed;
        let ended = failed
            .iter()
            .filter(|f| f.scope == domain::AssessmentScope::Branch(branch.key.clone()))
            .map(|f| f.ended_at)
            .max();
        let target = topic.target_level.level();
        let retry = match ended {
            Some(ended) => domain::assessment_retry(&skills, target, ended, now),
            None if skills.iter().all(|s| s.level >= target) => domain::AssessmentRetry::Ready,
            None => domain::AssessmentRetry::SkillsBelowTarget,
        };
        Ok(diagnosis_pending || retry != domain::AssessmentRetry::Ready)
    }
}

/// The lesson kind of a startable step kind. Only the kinds `is_startable`
/// lets through reach it; the others are refused by check 1.
const fn lesson_kind(kind: NextStepKind) -> LessonKind {
    match kind {
        NextStepKind::Diagnostic => LessonKind::Diagnostic,
        NextStepKind::BranchAssessment => LessonKind::BranchAssessment,
        NextStepKind::FinalAssessment => LessonKind::FinalAssessment,
        _ => LessonKind::Lesson,
    }
}
