//! The `skill_decomposition` job: splits a topic into skills once its research
//! is done and saves the proposal (`docs/contracts/jobs.md` §1-2,
//! `mission.md` §5, `skills.md` §3). The model call itself is
//! [`SkillDecomposer`]; this is the job around it: reading, steps, saving,
//! events and errors.

use std::sync::Arc;

use async_trait::async_trait;
use domain::{
    Clock, JobErrorCode, JobId, JobKind, JobProgress, JobResult, Mission, MissionRepository,
    Resource, ResourceRepository, SkillBranch, SkillKey, SkillRepository, SkillsStamps,
    SkillsState, Topic, TopicEvent, TopicEventPayload, TopicEventPublisher, TopicRepository,
};

use crate::jobs::{JobContext, JobFailure, JobHandler, JobService};
use crate::plan_skills::structure_of;
use crate::skill_decomposition::{
    CurrentSkills, Decomposition, DecompositionError, DecompositionInput, SkillDecomposer,
};
use crate::skill_version::{active_tree, merge, retired_keys};
use crate::skills::FIRST_VERSION;
use crate::structured::Spent;
use crate::time_util::now_millis;

/// Handler of `skill_decomposition` jobs: the first decomposition of a topic
/// (no records to assign, no current skills) and the new version after a
/// confirmed mission change (the current skills and the retired keys are
/// passed, the answer is merged with what is stored).
pub struct RunSkillDecomposition {
    topics: Arc<dyn TopicRepository>,
    missions: Arc<dyn MissionRepository>,
    resources: Arc<dyn ResourceRepository>,
    skills: Arc<dyn SkillRepository>,
    events: Arc<dyn TopicEventPublisher>,
    decomposer: SkillDecomposer,
    clock: Arc<dyn Clock>,
}

impl RunSkillDecomposition {
    #[must_use]
    pub fn new(
        topics: Arc<dyn TopicRepository>,
        missions: Arc<dyn MissionRepository>,
        resources: Arc<dyn ResourceRepository>,
        skills: Arc<dyn SkillRepository>,
        events: Arc<dyn TopicEventPublisher>,
        decomposer: SkillDecomposer,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            topics,
            missions,
            resources,
            skills,
            events,
            decomposer,
            clock,
        }
    }
}

#[async_trait]
impl JobHandler for RunSkillDecomposition {
    fn needs_llm(&self) -> bool {
        true
    }

    async fn run(&self, ctx: &JobContext) -> Result<JobResult, JobFailure> {
        self.decompose(ctx)
            .await
            .map(|()| JobResult::Empty)
            .map_err(JobFailure)
    }
}

/// Extra decompositions when the mission changes under a running job: the
/// last result is saved after that, so a person who keeps editing cannot
/// keep the job running for ever.
const MAX_MISSION_REDOS: u32 = 2;

/// What is stored when the job starts: the model is told the active map
/// and the keys it must not reuse when the topic is being re-decomposed.
struct Prior {
    stored: Vec<SkillBranch>,
    active: Vec<SkillBranch>,
    retired: Vec<SkillKey>,
    changing: bool,
}

impl RunSkillDecomposition {
    async fn decompose(&self, ctx: &JobContext) -> Result<(), JobErrorCode> {
        let job = ctx.job().await;
        let topic_id = job.topic_id;
        let internal = |what: &str, e: &dyn std::fmt::Display| {
            tracing::error!(job = %job.id, error = %e, "skill decomposition: cannot {what}");
            JobErrorCode::Internal
        };
        let Some(topic) = self
            .topics
            .get_system(topic_id)
            .await
            .map_err(|e| internal("read the topic", &e))?
        else {
            tracing::warn!(job = %job.id, "skill decomposition: the topic is gone");
            return Err(JobErrorCode::Internal);
        };
        // A run repeated after a restart, or queued twice by a re-research:
        // the proposal is already there and must not be replaced (that would
        // throw away a confirmation).
        if matches!(
            topic.skills_state,
            SkillsState::Proposed | SkillsState::Confirmed
        ) {
            tracing::info!(job = %job.id, "skill decomposition: the topic already has skills");
            return Ok(());
        }
        let Some(mut mission) = self
            .missions
            .current(topic_id)
            .await
            .map_err(|e| internal("read the mission", &e))?
        else {
            tracing::error!(job = %job.id, "skill decomposition: the topic has no confirmed mission");
            return Err(JobErrorCode::Internal);
        };
        let resources = self
            .resources
            .get(topic_id)
            .await
            .map_err(|e| internal("read the sources", &e))?
            .resources;

        let lang = ctx.language();
        ctx.progress(JobProgress::step("decomposing").with_message(lang.pick(
            "Ho letto la mission e le fonti",
            "I read the mission and the sources",
        )))
        .await;
        // The variant is told by what is stored, not by a flag: a topic that has
        // a version and active skills is being re-decomposed (the duplicate
        // run is the `proposed`/`confirmed` guard above).
        let stored = self
            .skills
            .branches(topic.user_id, topic_id)
            .await
            .map_err(|e| internal("read the stored skills", &e))?;
        let active = active_tree(&stored);
        let changing = topic.skills_version.is_some() && !active.is_empty();
        let retired = if changing {
            retired_keys(&stored)
        } else {
            Vec::new()
        };
        let prior = Prior {
            stored,
            active,
            retired,
            changing,
        };

        // A mission confirmed while the model works does not start a second
        // job (one per topic): this one decomposes again with the new text.
        let mut redone = 0;
        let decomposition = loop {
            let decomposition = self
                .run_model(job.id, &topic, &mission, &resources, &prior)
                .await?;
            let latest = match self.missions.current(topic_id).await {
                Ok(Some(latest)) if latest.version != mission.version => latest,
                Ok(_) => break decomposition,
                Err(e) => {
                    tracing::warn!(job = %job.id, error = %e, "skill decomposition: cannot re-read the mission");
                    break decomposition;
                }
            };
            if redone >= MAX_MISSION_REDOS {
                tracing::warn!(job = %job.id, "skill decomposition: the mission kept changing, saving a map built from an older one");
                break decomposition;
            }
            redone += 1;
            tracing::info!(job = %job.id, from = mission.version, to = latest.version, "skill decomposition: the mission changed, decomposing again");
            mission = latest;
        };

        self.save(ctx, &topic, &prior, &decomposition).await
    }

    /// Reports the step and stores the new version.
    async fn save(
        &self,
        ctx: &JobContext,
        topic: &Topic,
        prior: &Prior,
        decomposition: &Decomposition,
    ) -> Result<(), JobErrorCode> {
        let job = ctx.job().await;
        let topic_id = topic.id;
        let lang = ctx.language();
        // The contract has no field for them (the `result` is null): the log
        // keeps the names, the step message tells the person there were some.
        for warning in &decomposition.warnings {
            tracing::warn!(job = %job.id, warning, "skill decomposition: output warning");
        }
        let skill_count: usize = decomposition
            .tree
            .branches()
            .iter()
            .map(|b| b.skills.len())
            .sum();
        let n = decomposition.warnings.len();
        let (it, en) = if n == 0 {
            (
                format!("Ho scomposto l'argomento in {skill_count} abilità"),
                format!("I split the topic into {skill_count} skills"),
            )
        } else {
            (
                format!("Ho scomposto in {skill_count} abilità ({n} da rivedere)"),
                format!("I split it into {skill_count} skills ({n} to review)"),
            )
        };
        let message = lang.pick(&it, &en).to_owned();
        ctx.progress(JobProgress::step("saving").with_message(&message))
            .await;

        // Standard mode keeps it `proposed` too: nobody is asked to confirm it
        // until the person switches to the socratic mode
        // (`folders-topics.md` §1). The rows and the move `generating` ->
        // `proposed` are one transaction: a map that is no longer `generating`
        // gets nothing written.
        let version = if prior.changing {
            topic.skills_version.map_or(FIRST_VERSION, |v| v + 1)
        } else {
            FIRST_VERSION
        };
        let branches = if prior.changing {
            merge(&prior.stored, &decomposition.tree)
        } else {
            decomposition.tree.branches().to_vec()
        };
        let applied = self
            .skills
            .save_version(
                topic.user_id,
                topic_id,
                &branches,
                version,
                self.clock.now(),
            )
            .await
            .map_err(|e| {
                tracing::error!(job = %job.id, error = %e, "skill decomposition: cannot store the skills");
                JobErrorCode::Internal
            })?;
        if applied {
            self.announce(topic).await;
        } else {
            tracing::warn!(job = %job.id, "skill decomposition: the map is no longer generating");
        }
        Ok(())
    }

    /// One model round (with its repair) for `mission`.
    async fn run_model(
        &self,
        job: JobId,
        topic: &Topic,
        mission: &Mission,
        resources: &[Resource],
        prior: &Prior,
    ) -> Result<Decomposition, JobErrorCode> {
        let input = DecompositionInput {
            topic_title: &topic.title,
            language: topic.language,
            mission: &mission.content,
            resources,
            existing: None,
            current: prior.changing.then(|| CurrentSkills {
                structure: structure_of(&prior.active),
                branches: &prior.active,
            }),
            retired_keys: &prior.retired,
        };
        let mut spent = Spent::default();
        let outcome = self.decomposer.decompose(&input, &mut spent).await;
        tracing::info!(
            job = %job,
            calls = spent.calls,
            input_tokens = spent.usage.input_tokens,
            output_tokens = spent.usage.output_tokens,
            "skill decomposition: model calls"
        );
        outcome.map_err(|e| {
            match &e {
                DecompositionError::InvalidOutput(problems) => {
                    tracing::warn!(job = %job, problems = problems.len(), "skill decomposition: invalid output");
                }
                other => tracing::error!(job = %job, error = %other, "skill decomposition failed"),
            }
            e.job_code()
        })
    }

    /// `topic_updated` (the new `skills_state`), then `skills_proposed`.
    async fn announce(&self, before: &Topic) {
        let topic = match self.topics.get_system(before.id).await {
            Ok(Some(topic)) => topic,
            Ok(None) => return,
            Err(e) => {
                tracing::warn!(error = %e, "cannot reload the topic after the decomposition");
                return;
            }
        };
        let at = now_millis(self.clock.as_ref());
        let topic_id = topic.id;
        self.events.publish(TopicEvent {
            topic_id,
            at,
            payload: TopicEventPayload::TopicUpdated(topic),
        });
        // Both modes get it (`mission.md` §5): in standard mode there is
        // nothing to confirm, but the app re-reads the map.
        self.events.publish(TopicEvent {
            topic_id,
            at,
            payload: TopicEventPayload::SkillsProposed,
        });
    }
}

/// Starts the `skill_decomposition` job of a topic whose research just
/// ended. Best effort: the research already succeeded and stays so.
pub(crate) async fn start_after_research(
    jobs: &JobService,
    topics: &dyn TopicRepository,
    events: &dyn TopicEventPublisher,
    clock: &dyn Clock,
    topic: &Topic,
) {
    // A re-research of a topic that has skills does not replace them: a new
    // version comes only with a confirmed mission change (`skills.md` §3).
    if matches!(
        topic.skills_state,
        SkillsState::Proposed | SkillsState::Confirmed
    ) {
        tracing::info!(topic = %topic.id, "research ended: the topic already has skills");
        return;
    }
    // Only a topic with no decomposition moves; one already `generating` is
    // being retried (the job failed before) and was announced when it moved.
    let moves_from = (topic.skills_state == SkillsState::None).then_some(SkillsState::None);
    queue_decomposition(jobs, topics, events, clock, topic, moves_from).await;
}

/// Starts the `skill_decomposition` job of a topic whose mission change was
/// just confirmed (`mission.md` §5). A topic with no skills yet, or whose job
/// is already running, does nothing: that job reads the current mission.
/// Best effort: the confirmation already happened and stays so.
pub(crate) async fn start_after_mission_change(
    jobs: &JobService,
    topics: &dyn TopicRepository,
    events: &dyn TopicEventPublisher,
    clock: &dyn Clock,
    topic: &Topic,
) {
    if !matches!(
        topic.skills_state,
        SkillsState::Proposed | SkillsState::Confirmed
    ) {
        return;
    }
    queue_decomposition(jobs, topics, events, clock, topic, Some(topic.skills_state)).await;
}

/// Moves the state from `moves_from` (when given) to `generating` with the
/// conditional transition, queues the job and announces the topic. The stored
/// skills and version stay untouched until the new version is saved.
async fn queue_decomposition(
    jobs: &JobService,
    topics: &dyn TopicRepository,
    events: &dyn TopicEventPublisher,
    clock: &dyn Clock,
    topic: &Topic,
    moves_from: Option<SkillsState>,
) {
    let mut written = false;
    // Only the mission-change path starts from a map that already exists.
    let mission_change = matches!(
        moves_from,
        Some(SkillsState::Proposed | SkillsState::Confirmed)
    );
    if let Some(from) = moves_from {
        let now = clock.now();
        match topics
            .transition_skills_state(
                topic.user_id,
                topic.id,
                from,
                SkillsState::Generating,
                SkillsStamps::default(),
                now,
            )
            .await
        {
            Ok(true) => written = true,
            Ok(false) => {
                tracing::info!(topic = %topic.id, "the skills state moved meanwhile");
                return;
            }
            Err(e) => {
                tracing::warn!(topic = %topic.id, error = %e, "cannot mark the skills as generating");
                return;
            }
        }
    }
    match jobs
        .enqueue(topic.user_id, topic.id, JobKind::SkillDecomposition)
        .await
    {
        Ok(_) => {}
        // First decomposition: the active job is the one that will read the
        // topic, nothing more to do. On the mission-change path this call
        // already moved the state to `generating`, and a job that is only
        // finishing would never leave it: it goes through the revert below.
        Err(crate::AppError::Conflict(_)) if !mission_change => {}
        Err(e) => {
            tracing::warn!(topic = %topic.id, error = %e, "cannot queue the skill decomposition");
            if let (true, Some(from)) = (written, moves_from) {
                // Back only if still `generating`: a job that started in the
                // meantime owns the state.
                let _ = topics
                    .transition_skills_state(
                        topic.user_id,
                        topic.id,
                        SkillsState::Generating,
                        from,
                        SkillsStamps::default(),
                        clock.now(),
                    )
                    .await;
            }
            return;
        }
    }
    if written && let Ok(Some(updated)) = topics.get_system(topic.id).await {
        events.publish(TopicEvent {
            topic_id: topic.id,
            at: now_millis(clock),
            payload: TopicEventPayload::TopicUpdated(updated),
        });
    }
}
