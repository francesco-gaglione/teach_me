//! The `skill_backfill` job: a topic that existed before skills gets its
//! decomposition, its records and cards are placed on the skills and the
//! levels are estimated from what was already studied
//! (`docs/contracts/skills.md` §7.5, `jobs.md` §1-2).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use async_trait::async_trait;
use domain::{
    Clock, JobErrorCode, JobProgress, JobResult, LearningRecord, LearningRecordId,
    LearningRepository, LessonRepository, MissionRepository, RecordCursor, RecordHistory,
    RecordSkill, RecordStatus, ResourceRepository, SkillBranch, SkillKey, SkillRepository,
    SkillsState, TopicEventPublisher, TopicRepository, backfill_estimate,
};

use crate::jobs::{JobContext, JobFailure, JobHandler};
use crate::skill_decomposition::{
    Decomposition, DecompositionError, DecompositionInput, ExistingTopic, SkillDecomposer,
};
use crate::skill_job::announce_proposed;
use crate::skills::FIRST_VERSION;
use crate::structured::Spent;

/// Rows per page when reading the records of the topic.
const RECORDS_PAGE: u32 = 200;

/// Handler of `skill_backfill` jobs. It mirrors `RunSkillDecomposition` for
/// the first map of a topic, with the records to assign; unlike it, it does
/// not redo the round when the mission changes meanwhile: the map is stamped
/// with the mission it was built from and the catch-up of the next read
/// (`DecompositionCatchUp`) sees the difference.
pub struct RunSkillBackfill {
    topics: Arc<dyn TopicRepository>,
    missions: Arc<dyn MissionRepository>,
    resources: Arc<dyn ResourceRepository>,
    lessons: Arc<dyn LessonRepository>,
    learning: Arc<dyn LearningRepository>,
    skills: Arc<dyn SkillRepository>,
    events: Arc<dyn TopicEventPublisher>,
    decomposer: SkillDecomposer,
    clock: Arc<dyn Clock>,
}

impl RunSkillBackfill {
    #[must_use]
    #[allow(clippy::too_many_arguments)] // one port per thing the job reads or writes
    pub fn new(
        topics: Arc<dyn TopicRepository>,
        missions: Arc<dyn MissionRepository>,
        resources: Arc<dyn ResourceRepository>,
        lessons: Arc<dyn LessonRepository>,
        learning: Arc<dyn LearningRepository>,
        skills: Arc<dyn SkillRepository>,
        events: Arc<dyn TopicEventPublisher>,
        decomposer: SkillDecomposer,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            topics,
            missions,
            resources,
            lessons,
            learning,
            skills,
            events,
            decomposer,
            clock,
        }
    }
}

#[async_trait]
impl JobHandler for RunSkillBackfill {
    fn needs_llm(&self) -> bool {
        true
    }

    async fn run(&self, ctx: &JobContext) -> Result<JobResult, JobFailure> {
        self.backfill(ctx)
            .await
            .map(|()| JobResult::Empty)
            .map_err(JobFailure)
    }
}

impl RunSkillBackfill {
    async fn backfill(&self, ctx: &JobContext) -> Result<(), JobErrorCode> {
        let job = ctx.job().await;
        let topic_id = job.topic_id;
        let internal = |what: &str, e: &dyn std::fmt::Display| {
            tracing::error!(job = %job.id, error = %e, "skill backfill: cannot {what}");
            JobErrorCode::Internal
        };
        let Some(topic) = self
            .topics
            .get_system(topic_id)
            .await
            .map_err(|e| internal("read the topic", &e))?
        else {
            tracing::warn!(job = %job.id, "skill backfill: the topic is gone");
            return Err(JobErrorCode::Internal);
        };
        // A run repeated after a restart: the proposal is already there and
        // replacing it would throw away a confirmation.
        if matches!(
            topic.skills_state,
            SkillsState::Proposed | SkillsState::Confirmed
        ) {
            tracing::info!(job = %job.id, "skill backfill: the topic already has skills");
            return Ok(());
        }
        // The trigger moves the topic to `generating` before queueing the job;
        // any other state means the trigger is wrong, and the save would be
        // refused after a paid model call.
        if topic.skills_state != SkillsState::Generating {
            tracing::error!(job = %job.id, state = ?topic.skills_state, "skill backfill: the topic is not generating");
            return Err(JobErrorCode::Internal);
        }
        let Some(mission) = self
            .missions
            .current(topic_id)
            .await
            .map_err(|e| internal("read the mission", &e))?
        else {
            tracing::error!(job = %job.id, "skill backfill: the topic has no confirmed mission");
            return Err(JobErrorCode::Internal);
        };
        let resources = self
            .resources
            .get(topic_id)
            .await
            .map_err(|e| internal("read the sources", &e))?
            .resources;
        let lessons = self
            .lessons
            .all_in_topic(topic_id)
            .await
            .map_err(|e| internal("read the lessons", &e))?;
        let records = self
            .active_records(topic_id)
            .await
            .map_err(|e| internal("read the records", &e))?;

        let lang = ctx.language();
        ctx.progress(JobProgress::step("decomposing").with_message(lang.pick(
            "Ho letto la mission, le lezioni e i record",
            "I read the mission, the lessons and the records",
        )))
        .await;
        let decomposition = self
            .run_model(
                job.id,
                &topic,
                &mission,
                &resources,
                ExistingTopic {
                    lessons: &lessons,
                    records: &records,
                },
            )
            .await?;
        for warning in &decomposition.warnings {
            tracing::warn!(job = %job.id, warning, "skill backfill: output warning");
        }

        // The model saw the records by `number`; the ones it was not shown
        // (over the cap) are simply not assigned and keep a NULL skill.
        let assignments = resolve_assignments(&records, &decomposition.record_assignments);
        ctx.progress(JobProgress::step("assigning").with_message(lang.pick(
            &format!("Ho assegnato {} record alle abilità", assignments.len()),
            &format!("I placed {} records on the skills", assignments.len()),
        )))
        .await;

        ctx.progress(JobProgress::step("estimating").with_message(lang.pick(
            "Ho stimato i livelli dalle ripetizioni fatte",
            "I estimated the levels from the reviews done",
        )))
        .await;
        let histories = self
            .learning
            .record_review_histories(topic_id)
            .await
            .map_err(|e| internal("read the review history", &e))?;
        let mut branches = decomposition.tree.branches().to_vec();
        estimate_levels(&mut branches, &assignments, &histories, self.clock.now());

        self.save(ctx, &topic, mission.version, &branches, &assignments)
            .await
    }

    /// Reports the step and stores the map with the assignments, then announces it.
    async fn save(
        &self,
        ctx: &JobContext,
        topic: &domain::Topic,
        mission_version: u32,
        branches: &[SkillBranch],
        assignments: &[RecordSkill],
    ) -> Result<(), JobErrorCode> {
        let job = ctx.job().await;
        ctx.progress(
            JobProgress::step("saving").with_message(
                ctx.language()
                    .pick("Salvo la scomposizione", "I save the decomposition"),
            ),
        )
        .await;
        let applied = self
            .skills
            .save_backfill(
                topic.user_id,
                topic.id,
                branches,
                FIRST_VERSION,
                mission_version,
                self.clock.now(),
                assignments,
            )
            .await
            .map_err(|e| {
                tracing::error!(job = %job.id, error = %e, "skill backfill: cannot store the skills");
                JobErrorCode::Internal
            })?;
        if applied {
            announce_proposed(
                self.topics.as_ref(),
                self.events.as_ref(),
                self.clock.as_ref(),
                topic.id,
            )
            .await;
        } else {
            tracing::warn!(job = %job.id, "skill backfill: the map is no longer generating");
        }
        Ok(())
    }

    /// One model round (with its repair) in the existing-Topic variant.
    async fn run_model(
        &self,
        job: domain::JobId,
        topic: &domain::Topic,
        mission: &domain::Mission,
        resources: &[domain::Resource],
        existing: ExistingTopic<'_>,
    ) -> Result<Decomposition, JobErrorCode> {
        let input = DecompositionInput {
            topic_title: &topic.title,
            language: topic.language,
            mission: &mission.content,
            resources,
            existing: Some(existing),
            current: None,
            retired_keys: &[],
        };
        let mut spent = Spent::default();
        let outcome = self.decomposer.decompose(&input, &mut spent).await;
        tracing::info!(
            job = %job,
            calls = spent.calls,
            input_tokens = spent.usage.input_tokens,
            output_tokens = spent.usage.output_tokens,
            "skill backfill: model calls"
        );
        outcome.map_err(|e| {
            match &e {
                DecompositionError::InvalidOutput(problems) => {
                    tracing::warn!(job = %job, problems = problems.len(), "skill backfill: invalid output");
                }
                other => tracing::error!(job = %job, error = %other, "skill backfill failed"),
            }
            e.job_code()
        })
    }

    /// Every active record of the topic.
    async fn active_records(
        &self,
        topic: domain::TopicId,
    ) -> Result<Vec<LearningRecord>, domain::RepositoryError> {
        let mut all = Vec::new();
        let mut after = None;
        loop {
            let page = self
                .learning
                .list_records(topic, true, after, RECORDS_PAGE)
                .await?;
            let Some(last) = page.last() else { break };
            after = Some(RecordCursor {
                number: last.number,
            });
            let full = page.len() >= RECORDS_PAGE as usize;
            all.extend(page);
            if !full {
                break;
            }
        }
        Ok(all)
    }
}

/// The records the model placed, each at most once (the first placement wins).
/// The model's numbers are those of the shown records: the active ones, the
/// highest `MAX_RECORDS_ASSIGNED`.
fn resolve_assignments(
    records: &[LearningRecord],
    placed: &[crate::skill_decomposition::RecordAssignment],
) -> Vec<RecordSkill> {
    let by_number: HashMap<u32, &LearningRecord> = records
        .iter()
        .filter(|r| r.status == RecordStatus::Active)
        .map(|r| (r.number, r))
        .collect();
    let mut seen = HashSet::new();
    placed
        .iter()
        .filter_map(|p| {
            let record = by_number.get(&p.record_number)?;
            seen.insert(record.id).then(|| RecordSkill {
                record_id: record.id,
                skill_key: p.skill_key.clone(),
            })
        })
        .collect()
}

/// Sets level, `estimated` and `peak_level` of every skill from its records
/// (`skills.md` §7.5). A record with no vote counts as one with 0 successful
/// reviews.
fn estimate_levels(
    branches: &mut [SkillBranch],
    assignments: &[RecordSkill],
    histories: &[domain::RecordReviewHistory],
    now: time::OffsetDateTime,
) {
    let known: HashMap<LearningRecordId, RecordHistory> =
        histories.iter().map(|h| (h.record_id, h.history)).collect();
    let mut per_skill: HashMap<&SkillKey, Vec<RecordHistory>> = HashMap::new();
    for a in assignments {
        per_skill.entry(&a.skill_key).or_default().push(
            known.get(&a.record_id).copied().unwrap_or(RecordHistory {
                successful_reviews: 0,
                last_again_at: None,
            }),
        );
    }
    for skill in branches.iter_mut().flat_map(|b| &mut b.skills) {
        let records = per_skill.get(&skill.key).map_or(&[][..], Vec::as_slice);
        skill.level = backfill_estimate(records, now);
        skill.estimated = true;
        skill.peak_level = domain::SkillLevel::ZERO;
    }
}
