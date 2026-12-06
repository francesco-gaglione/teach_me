//! Starting the next step (`POST /topics/{id}/next-step/start`,
//! `docs/contracts/skills.md` §10): the checks in the contract's order, then
//! the action. Only the lesson is wired; the other kinds answer
//! `NotImplemented` until the diagnostic, assessment and Tutor flows exist.

use std::sync::Arc;

use domain::{
    CheckVia, Clock, FinalAvailability, IssueKind, Job, NextStepKind, RequestedAction,
    SkillRepository, SkillStatus, SkillsState, TopicId, TopicMode, TopicRepository, TutorSession,
    UserId, ValidationIssue, check_action, final_availability,
};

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
}

pub struct StepStarter {
    steps: Arc<NextStepService>,
    lessons: Arc<LessonService>,
    topics: Arc<dyn TopicRepository>,
    skills: Arc<dyn SkillRepository>,
    sessions: Arc<TutorSessionService>,
    clock: Arc<dyn Clock>,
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
        }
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
            let availability = final_availability(
                topic.tutoring_mode,
                topic.skills_state == SkillsState::Confirmed,
                &branches,
                topic.target_level,
                &[],
                self.clock.now(),
            );
            if availability != FinalAvailability::Available {
                return Err(AppError::Conflict(ConflictReason::AssessmentLocked));
            }
        } else {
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
        // 6. Temporary: only the lesson, and the diagnostic and the recheck in
        // chat, are wired (assessments in chat: issue #40; the other kinds as
        // a lesson: issue #15). A missing `via` means lesson.
        let chat = action.via == Some(CheckVia::Chat);
        if chat
            && matches!(
                action.kind,
                NextStepKind::Diagnostic | NextStepKind::Recheck
            )
        {
            // Every refusal (an exam session already open, a skill gone) comes
            // from the start itself, before it writes anything: `last_check_via`
            // is saved only once the session exists (§10: a refused start
            // writes nothing).
            let session = match (
                action.kind,
                step.skill_key.as_ref(),
                step.branch_key.as_ref(),
            ) {
                (NextStepKind::Recheck, Some(skill), _) => {
                    self.sessions.start_recheck(user, topic_id, skill).await?
                }
                (NextStepKind::Diagnostic, _, Some(branch)) => {
                    self.sessions
                        .start_diagnostic(user, topic_id, branch.clone())
                        .await?
                }
                // `check_action` matched the step, which always names them.
                _ => return Err(AppError::Conflict(ConflictReason::NotNextStep)),
            };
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
        if action.kind != NextStepKind::Lesson {
            return Err(AppError::NotImplemented);
        }
        // 7. `check_action` already refused `chat`; a missing `via` means lesson.
        // The choice is saved first: a failed write must not leave a running
        // job behind a 500.
        self.topics
            .update_last_check_via(user, topic_id, CheckVia::Lesson)
            .await?;
        let job = self.lessons.request_generation(user, topic_id).await?;
        Ok(StartOutcome::Lesson(job))
    }
}
