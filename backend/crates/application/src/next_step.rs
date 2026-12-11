//! The next step of a topic (`docs/contracts/skills.md` §9): gathers the
//! state the pure domain decision reads.

use std::sync::Arc;

use domain::{
    Clock, JobKind, JobRepository, JobStatus, LessonRepository, LessonStatus, NextStep,
    NextStepInput, NextStepKind, OpenLesson, ReviewRepository, SkillKey, SkillRepository,
    SkillStatus, SkillsState, Topic, TopicId, TopicMode, TopicRepository, UserId, next_step,
};

use crate::error::{AppError, ConflictReason};

/// The computed step with the topic it was computed for, so a caller that
/// acts on the step (`start`, lesson requests) does not read the topic twice.
#[derive(Debug, Clone)]
pub struct ComputedStep {
    pub topic: Topic,
    pub step: NextStep,
}

pub struct NextStepService {
    topics: Arc<dyn TopicRepository>,
    skills: Arc<dyn SkillRepository>,
    reviews: Arc<dyn ReviewRepository>,
    lessons: Arc<dyn LessonRepository>,
    jobs: Arc<dyn JobRepository>,
    clock: Arc<dyn Clock>,
    catch_up: Option<Arc<crate::DecompositionCatchUp>>,
    /// Chat assessments count next to the assessment lessons (`skills.md` §7.8).
    chat_assessments: Option<Arc<dyn domain::TutorSessionRepository>>,
}

impl NextStepService {
    #[must_use]
    pub fn new(
        topics: Arc<dyn TopicRepository>,
        skills: Arc<dyn SkillRepository>,
        reviews: Arc<dyn ReviewRepository>,
        lessons: Arc<dyn LessonRepository>,
        jobs: Arc<dyn JobRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            topics,
            skills,
            reviews,
            lessons,
            jobs,
            clock,
            catch_up: None,
            chat_assessments: None,
        }
    }

    /// Lets the cooldown read the assessments held in chat too.
    #[must_use]
    pub fn with_chat_assessments(
        mut self,
        sessions: Arc<dyn domain::TutorSessionRepository>,
    ) -> Self {
        self.chat_assessments = Some(sessions);
        self
    }

    /// Lets a read queue the decomposition of a map older than the confirmed
    /// mission, so the step is computed on the topic as it is afterwards.
    #[must_use]
    pub fn with_catch_up(mut self, catch_up: Arc<crate::DecompositionCatchUp>) -> Self {
        self.catch_up = Some(catch_up);
        self
    }

    /// Its only write is the catch-up: `skill_backfill` for a ready topic
    /// with no map, a decomposition for a map older than the confirmed mission.
    /// `NotFound` for another user's topic; `Conflict(NoActiveSkills)` for a
    /// confirmed topic without an active skill.
    pub async fn next(&self, user: UserId, topic_id: TopicId) -> Result<NextStep, AppError> {
        Ok(self.compute_for(user, topic_id, true).await?.step)
    }

    /// The failed assessments of the topic with their end, for the cooldown
    /// of a mode that reads no step (standard mode's final assessment).
    pub async fn failed_assessments(
        &self,
        user: UserId,
        topic_id: TopicId,
    ) -> Result<Vec<domain::FailedAssessment>, AppError> {
        let mut failed =
            domain::failed_assessments(&self.lessons.assessments(user, topic_id).await?);
        if let Some(sessions) = &self.chat_assessments {
            failed.extend(domain::failed_chat_assessments(
                &sessions.finished_assessments(user, topic_id).await?,
            ));
        }
        Ok(failed)
    }

    /// Whether the topic has an unfinished lesson of `kind`, whatever its
    /// branch (standard mode has no step to carry a `lesson_id`).
    pub async fn has_open_lesson(
        &self,
        topic_id: TopicId,
        kind: domain::LessonKind,
    ) -> Result<bool, AppError> {
        Ok(self
            .lessons
            .all_in_topic(topic_id)
            .await?
            .iter()
            .any(|l| l.kind == kind && l.status != LessonStatus::Completed))
    }

    /// The guard of `POST /topics/{id}/lessons`: in socratic mode a lesson is
    /// generated only when the next step is a lesson; standard mode has no
    /// path and no constraint. Returns the branch of the lesson to generate:
    /// the step's one in socratic mode, none in standard mode.
    pub async fn require_lesson_step(
        &self,
        user: UserId,
        topic_id: TopicId,
    ) -> Result<Option<SkillKey>, AppError> {
        let computed = self.compute(user, topic_id).await?;
        if computed.topic.tutoring_mode == TopicMode::Socratic
            && computed.topic.skills_state != SkillsState::Confirmed
        {
            // Before the step check: an unconfirmed map has no lesson step.
            return Err(AppError::Conflict(ConflictReason::SkillsNotConfirmed));
        }
        if computed.topic.tutoring_mode == TopicMode::Socratic
            && computed.step.kind != NextStepKind::Lesson
        {
            return Err(AppError::Conflict(ConflictReason::NotNextStep));
        }
        Ok(match computed.topic.tutoring_mode {
            TopicMode::Socratic => computed.step.branch_key,
            TopicMode::Standard => None,
        })
    }

    /// The skills whose recheck session is closed with the answer still
    /// `pending` (grading deferred or failed; the `tutor_grading` job retries
    /// it). Until it settles `recheck_due_at` stays past, so without this the
    /// step would offer the same recheck again. Needs the sessions port: a
    /// service built without it (some tests) reads none.
    async fn rechecks_awaiting_grade(
        &self,
        user: UserId,
        topic_id: TopicId,
    ) -> Result<Vec<SkillKey>, AppError> {
        let Some(sessions) = &self.chat_assessments else {
            return Ok(Vec::new());
        };
        Ok(sessions.skills_with_pending_recheck(user, topic_id).await?)
    }

    /// The unfinished lessons of the topic as the decision reads them.
    async fn open_lessons(
        &self,
        user: UserId,
        topic_id: TopicId,
        branches: &[domain::SkillBranch],
    ) -> Result<Vec<OpenLesson>, AppError> {
        let mut open = Vec::new();
        for l in self
            .lessons
            .all_in_topic(topic_id)
            .await?
            .into_iter()
            .filter(|l| l.status != LessonStatus::Completed)
        {
            let branch_key = match l.branch_key.clone() {
                None if l.kind == domain::LessonKind::Lesson => {
                    self.inferred_branch(user, &l, branches).await?
                }
                other => other,
            };
            open.push(OpenLesson {
                branch_key,
                kind: l.kind,
                lesson_id: l.id,
                created_at: l.created_at,
            });
        }
        Ok(open)
    }

    /// The branch of an open lesson stored without one (a row from before the
    /// branch was kept, or a lesson queued outside a lesson step): the one
    /// branch all its skills belong to, read from `skill_keys` or, when empty,
    /// from the skills its exercises cite. Skills in several branches, or
    /// none known, leave it unmatched: a wrong guess would hide the step.
    async fn inferred_branch(
        &self,
        user: UserId,
        lesson: &domain::Lesson,
        branches: &[domain::SkillBranch],
    ) -> Result<Option<SkillKey>, AppError> {
        let mut keys = lesson.skill_keys.clone();
        if keys.is_empty()
            && let Some(stored) = self.lessons.get(user, lesson.id).await?
        {
            keys = domain::LessonExercises::from_document(&stored.document)
                .iter()
                .filter_map(|e| e.skill.clone())
                .collect();
        }
        let mut found: Option<&SkillKey> = None;
        for key in &keys {
            let Some(branch) = branches
                .iter()
                .find(|b| b.skills.iter().any(|s| s.key == *key))
            else {
                return Ok(None);
            };
            match found {
                Some(prev) if *prev != branch.key => return Ok(None),
                _ => found = Some(&branch.key),
            }
        }
        Ok(found.cloned())
    }

    /// Like [`next`](Self::next), with the topic and its mode. The one place
    /// that gathers the input of the decision, shared with `start` and the
    /// lesson request guard.
    pub async fn compute(&self, user: UserId, topic_id: TopicId) -> Result<ComputedStep, AppError> {
        self.compute_for(user, topic_id, false).await
    }

    /// `backfill`: the read of `GET /next-step` may start `skill_backfill`;
    /// the guards of the POSTs never do (`skills.md` §10 names the two GETs).
    async fn compute_for(
        &self,
        user: UserId,
        topic_id: TopicId,
        backfill: bool,
    ) -> Result<ComputedStep, AppError> {
        let mut topic = self
            .topics
            .get(user, topic_id)
            .await?
            .ok_or(AppError::NotFound)?;
        // The backfill starts in any mode; only socratic topics use the map to
        // decide the step, so a standard-mode topic's map is caught up by
        // `GET /skills` when somebody reads it.
        if let Some(catch_up) = &self.catch_up
            && catch_up
                .run(&topic, backfill, topic.tutoring_mode == TopicMode::Socratic)
                .await
        {
            topic = self
                .topics
                .get(user, topic_id)
                .await?
                .ok_or(AppError::NotFound)?;
        }
        // Standard mode has no path: no other state is read.
        let socratic = topic.tutoring_mode == TopicMode::Socratic;
        let now = self.clock.now();

        let branches = if socratic {
            self.skills.branches(user, topic_id).await?
        } else {
            Vec::new()
        };
        // Checked before the decision, as `start` does (`skills.md` §10 check
        // 2), so a due review cannot hide it. Standard mode reads no skills.
        if socratic
            && topic.skills_state == SkillsState::Confirmed
            && !branches
                .iter()
                .flat_map(|b| &b.skills)
                .any(|s| s.status == SkillStatus::Active)
        {
            return Err(AppError::Conflict(ConflictReason::NoActiveSkills));
        }
        let reviews_due = if socratic {
            self.reviews
                .due_stats(user, now, Some(topic_id))
                .await?
                .due_count
        } else {
            0
        };
        let decomposition_job = if socratic
            && matches!(
                topic.skills_state,
                SkillsState::None | SkillsState::Generating
            ) {
            crate::jobs::latest_skill_job(self.jobs.as_ref(), topic_id)
                .await?
                .map(|j| j.id)
        } else {
            None
        };
        let lesson_generation = if socratic {
            self.jobs
                .latest(topic_id, JobKind::LessonGeneration, None)
                .await?
                .filter(|j| matches!(j.status, JobStatus::Queued | JobStatus::Running))
                .map(|j| j.id)
        } else {
            None
        };
        let open_lessons = if socratic {
            self.open_lessons(user, topic_id, &branches).await?
        } else {
            Vec::new()
        };

        let failed_assessments = if socratic {
            self.failed_assessments(user, topic_id).await?
        } else {
            Vec::new()
        };
        let awaiting = if socratic {
            self.rechecks_awaiting_grade(user, topic_id).await?
        } else {
            Vec::new()
        };
        let input = NextStepInput {
            mode: topic.tutoring_mode,
            skills_state: topic.skills_state,
            decomposition_job,
            completion: topic.completion,
            target: topic.target_level,
            branches: &branches,
            reviews_due,
            lesson_generation,
            failed_assessments: &failed_assessments,
            open_lessons: &open_lessons,
            last_check_via: topic.last_check_via,
            rechecks_awaiting_grade: &awaiting,
            now,
        };
        // `NoActiveSkills` was handled above; kept mapped in case the domain
        // finds it for another reason.
        let step =
            next_step(&input).map_err(|_| AppError::Conflict(ConflictReason::NoActiveSkills))?;
        Ok(ComputedStep { topic, step })
    }
}
