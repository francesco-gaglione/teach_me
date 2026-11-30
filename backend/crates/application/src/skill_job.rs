//! The `skill_decomposition` job: splits a topic into skills once its research
//! is done and saves the proposal (`docs/contracts/jobs.md` §1-2,
//! `mission.md` §5, `skills.md` §3). The model call itself is
//! [`SkillDecomposer`]; this is the job around it: reading, steps, saving,
//! events and errors.

use std::sync::Arc;

use async_trait::async_trait;
use domain::{
    Clock, JobErrorCode, JobId, JobKind, JobProgress, JobResult, JobStatus, Mission,
    MissionRepository, Resource, ResourceRepository, SkillBranch, SkillKey, SkillRepository,
    SkillsStamps, SkillsState, Topic, TopicEvent, TopicEventPayload, TopicEventPublisher,
    TopicRepository, TopicState,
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

/// What a round of the job asks next.
#[derive(Debug, PartialEq, Eq)]
enum Round {
    Done,
    Again,
}

/// What is stored when the job starts: the model is told the active map
/// and the keys it must not reuse when the topic is being re-decomposed.
struct Prior {
    stored: Vec<SkillBranch>,
    active: Vec<SkillBranch>,
    retired: Vec<SkillKey>,
    changing: bool,
}

impl RunSkillDecomposition {
    /// Rounds of the job: each reads the stored map, decomposes, saves, and
    /// looks once more at the mission. The job itself is still active while it
    /// does, so a mission confirmed in the last windows cannot be queued as a
    /// second job (one active job per kind and topic): it is redone in place.
    /// `redone` is shared by all rounds, so the extra work stays bounded.
    async fn decompose(&self, ctx: &JobContext) -> Result<(), JobErrorCode> {
        let mut redone = 0;
        while self.round(ctx, &mut redone).await? == Round::Again {}
        Ok(())
    }

    async fn round(&self, ctx: &JobContext, redone: &mut u32) -> Result<Round, JobErrorCode> {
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
            return Ok(Round::Done);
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
            if *redone >= MAX_MISSION_REDOS {
                tracing::warn!(job = %job.id, "skill decomposition: the mission kept changing, saving a map built from an older one");
                break decomposition;
            }
            *redone += 1;
            tracing::info!(job = %job.id, from = mission.version, to = latest.version, "skill decomposition: the mission changed, decomposing again");
            mission = latest;
        };

        // The map is stamped with the mission its model round used, not with
        // the latest one: if the loop above gave up (cap, read error) the
        // stamp stays behind and the catch-up sees it.
        let built_from = mission.version;
        if !self
            .save(ctx, &topic, &prior, &decomposition, built_from)
            .await?
        {
            return Ok(Round::Done);
        }

        self.after_save(&job.id, &topic, built_from, redone).await
    }

    /// What the job does once its map is saved: look at the mission again.
    async fn after_save(
        &self,
        job: &JobId,
        topic: &Topic,
        built_from: u32,
        redone: &mut u32,
    ) -> Result<Round, JobErrorCode> {
        let topic_id = topic.id;
        // Window 1 (between the last re-read and the save) and window 2 (after
        // the save, before the job ends) both end here: the save is committed,
        // so any mission confirmed before this read is newer than the stamp.
        // One confirmed after it finds either no active job (and queues its own
        // through `start_after_mission_change`) or this one still active (the
        // enqueue conflicts and leaves the map `generating`, see
        // `queue_skill_job`); in that last race nobody is left to redo it
        // and the next read of the map does (`DecompositionCatchUp`).
        match self.missions.current(topic_id).await {
            Ok(Some(latest)) if latest.version > built_from => {
                if *redone >= MAX_MISSION_REDOS {
                    tracing::warn!(job = %job, "skill decomposition: the mission changed after the save and the redo budget is spent");
                    return Ok(Round::Done);
                }
                *redone += 1;
                tracing::info!(job = %job, from = built_from, to = latest.version, "skill decomposition: the mission changed after the save, decomposing again");
                self.reopen(topic).await;
                Ok(Round::Again)
            }
            Ok(_) => Ok(Round::Done),
            Err(e) => {
                tracing::warn!(job = %job, error = %e, "skill decomposition: cannot re-read the mission after the save");
                Ok(Round::Done)
            }
        }
    }

    /// Puts the just-saved map back to `generating` for another round. A
    /// concurrent mission change may have done it already (it moves the state
    /// and then conflicts with this very job): then nothing moves, which is fine.
    async fn reopen(&self, topic: &Topic) {
        for from in [SkillsState::Proposed, SkillsState::Confirmed] {
            match self
                .topics
                .transition_skills_state(
                    topic.user_id,
                    topic.id,
                    from,
                    SkillsState::Generating,
                    SkillsStamps::default(),
                    self.clock.now(),
                )
                .await
            {
                Ok(true) => {
                    if let Ok(Some(updated)) = self.topics.get_system(topic.id).await {
                        self.events.publish(TopicEvent {
                            topic_id: topic.id,
                            at: now_millis(self.clock.as_ref()),
                            payload: TopicEventPayload::TopicUpdated(updated),
                        });
                    }
                    return;
                }
                Ok(false) => {}
                Err(e) => {
                    tracing::warn!(topic = %topic.id, error = %e, "cannot reopen the skills for another round");
                    return;
                }
            }
        }
    }

    /// Reports the step and stores the new version.
    async fn save(
        &self,
        ctx: &JobContext,
        topic: &Topic,
        prior: &Prior,
        decomposition: &Decomposition,
        built_from: u32,
    ) -> Result<bool, JobErrorCode> {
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
                built_from,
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
        Ok(applied)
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

    async fn announce(&self, before: &Topic) {
        announce_proposed(
            self.topics.as_ref(),
            self.events.as_ref(),
            self.clock.as_ref(),
            before.id,
        )
        .await;
    }
}

/// `topic_updated` (the new `skills_state`), then `skills_proposed`.
pub(crate) async fn announce_proposed(
    topics: &dyn TopicRepository,
    events: &dyn TopicEventPublisher,
    clock: &dyn Clock,
    topic_id: domain::TopicId,
) {
    let topic = match topics.get_system(topic_id).await {
        Ok(Some(topic)) => topic,
        Ok(None) => return,
        Err(e) => {
            tracing::warn!(error = %e, "cannot reload the topic after the decomposition");
            return;
        }
    };
    let at = now_millis(clock);
    events.publish(TopicEvent {
        topic_id,
        at,
        payload: TopicEventPayload::TopicUpdated(topic),
    });
    // Both modes get it (`mission.md` §5): in standard mode there is
    // nothing to confirm, but the app re-reads the map.
    events.publish(TopicEvent {
        topic_id,
        at,
        payload: TopicEventPayload::SkillsProposed,
    });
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
    // A read of the topic right after the research may have started the
    // backfill (the topic was already `ready`): it builds the first map.
    match jobs.latest(topic.id, JobKind::SkillBackfill).await {
        Ok(Some(job)) if job.status.is_active() => {
            tracing::info!(topic = %topic.id, "research ended: a backfill is already building the skills");
            return;
        }
        Ok(_) => {}
        Err(e) => {
            tracing::warn!(topic = %topic.id, error = %e, "research ended: cannot read the latest backfill");
        }
    }
    // Only a topic with no decomposition moves; one already `generating` is
    // being retried (the job failed before) and was announced when it moved.
    let moves_from = (topic.skills_state == SkillsState::None).then_some(SkillsState::None);
    queue_skill_job(
        jobs,
        topics,
        events,
        clock,
        topic,
        moves_from,
        JobKind::SkillDecomposition,
    )
    .await;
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
    queue_skill_job(
        jobs,
        topics,
        events,
        clock,
        topic,
        Some(topic.skills_state),
        JobKind::SkillDecomposition,
    )
    .await;
}

/// Moves the state from `moves_from` (when given) to `generating` with the
/// conditional transition, queues the job and announces the topic. The stored
/// skills and version stay untouched until the new version is saved.
async fn queue_skill_job(
    jobs: &JobService,
    topics: &dyn TopicRepository,
    events: &dyn TopicEventPublisher,
    clock: &dyn Clock,
    topic: &Topic,
    moves_from: Option<SkillsState>,
    kind: JobKind,
) -> bool {
    let mut written = false;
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
                return false;
            }
            Err(e) => {
                tracing::warn!(topic = %topic.id, error = %e, "cannot mark the skills as generating");
                return false;
            }
        }
    }
    match jobs.enqueue(topic.user_id, topic.id, kind).await {
        // An active job exists. First decomposition: it is the one that will
        // read the topic, nothing more to do. Mission change: the map was
        // `proposed`/`confirmed`, so that job already saved and is only
        // finishing (or redoing, see `RunSkillDecomposition::round`). The
        // state stays `generating` and is NOT put back: reverting would race
        // with the job's own redo (it would flip a map that job is rebuilding
        // under it and make its save a no-op, losing this very mission).
        // If the job ends without having seen this mission, the next read of
        // the map finds `generating` with a succeeded job and a stale stamp
        // and queues the decomposition (`DecompositionCatchUp`).
        Ok(_) | Err(crate::AppError::Conflict(_)) => {}
        Err(e) => {
            tracing::warn!(topic = %topic.id, error = %e, kind = %kind, "cannot queue the skill job");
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
            return false;
        }
    }
    if written && let Ok(Some(updated)) = topics.get_system(topic.id).await {
        events.publish(TopicEvent {
            topic_id: topic.id,
            at: now_millis(clock),
            payload: TopicEventPayload::TopicUpdated(updated),
        });
    }
    written
}

/// Read-time safety net: a map built from an older confirmed mission than the
/// current one gets a new decomposition queued, whatever race lost the change
/// (`docs/contracts/skills.md` §3). Shared by `GET /topics/{id}/skills` and
/// `GET /topics/{id}/next-step`; best effort, a read never fails because of it.
pub struct DecompositionCatchUp {
    jobs: Arc<JobService>,
    topics: Arc<dyn TopicRepository>,
    missions: Arc<dyn MissionRepository>,
    skills: Arc<dyn SkillRepository>,
    events: Arc<dyn TopicEventPublisher>,
    clock: Arc<dyn Clock>,
}

impl DecompositionCatchUp {
    #[must_use]
    pub fn new(
        jobs: Arc<JobService>,
        topics: Arc<dyn TopicRepository>,
        missions: Arc<dyn MissionRepository>,
        skills: Arc<dyn SkillRepository>,
        events: Arc<dyn TopicEventPublisher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            jobs,
            topics,
            missions,
            skills,
            events,
            clock,
        }
    }

    /// The one read-side entry point of both `GET`s. Starts `skill_backfill`
    /// for a ready topic with no map (any mode), once; then, when
    /// `mission_catch_up`, queues the decomposition if the confirmed mission
    /// is newer than the one the map was built from and no job is working on
    /// it. `true` when it tried (the topic may have changed: the caller reads
    /// it again).
    pub(crate) async fn run(&self, topic: &Topic, backfill: bool, mission_catch_up: bool) -> bool {
        if backfill && self.start_backfill(topic).await {
            return true;
        }
        mission_catch_up && self.catch_up_mission(topic).await
    }

    /// `skill_backfill`, once per topic (`skills.md` §10): only a ready topic
    /// with no map and no backfill job ever created, whatever its status. A
    /// failed one waits for the person's retry. The state moves `none` ->
    /// `generating` conditionally, so concurrent reads create one job. A user
    /// without a model key writes nothing (as the mission catch-up).
    async fn start_backfill(&self, topic: &Topic) -> bool {
        if topic.state != TopicState::Ready || topic.skills_state != SkillsState::None {
            return false;
        }
        // Never after a decomposition (the research queues it), nor while a
        // research is still finishing: the topic turns `ready` a moment
        // before the research job ends and queues that decomposition.
        for (kind, active_only) in [
            (JobKind::SkillBackfill, false),
            (JobKind::SkillDecomposition, false),
            (JobKind::Research, true),
        ] {
            match self.jobs.latest(topic.id, kind).await {
                Ok(Some(job)) if !active_only || job.status.is_active() => return false,
                Ok(_) => {}
                Err(e) => {
                    tracing::warn!(topic = %topic.id, error = %e, "backfill: cannot read the latest job");
                    return false;
                }
            }
        }
        // Without a key the enqueue would fail after the state moved: no write
        // at all, the first read after a key is added starts it.
        if !self.jobs.llm_key_available(topic.user_id).await {
            return false;
        }
        tracing::info!(topic = %topic.id, "backfill: starting the first decomposition of an existing topic");
        queue_skill_job(
            &self.jobs,
            self.topics.as_ref(),
            self.events.as_ref(),
            self.clock.as_ref(),
            topic,
            Some(SkillsState::None),
            JobKind::SkillBackfill,
        )
        .await
    }

    async fn catch_up_mission(&self, topic: &Topic) -> bool {
        // `proposed`/`confirmed` move to `generating` with the job. A map that
        // is already `generating` is an orphan only if its latest job
        // succeeded (a mission change that raced the end of that job): a
        // queued or running job will read the mission itself, and a failed one
        // waits for the person's retry (`skills.md` §3), so a failing model
        // is never called again on every read.
        let moves_from = match topic.skills_state {
            SkillsState::Proposed | SkillsState::Confirmed => Some(topic.skills_state),
            SkillsState::Generating => None,
            SkillsState::None => return false,
        };
        // A topic without a stamp has no map built by a job (or is a backfill
        // case): its first decomposition is not this function's business.
        let stamp = match self
            .skills
            .built_from_mission(topic.user_id, topic.id)
            .await
        {
            Ok(Some(stamp)) => stamp,
            Ok(None) => return false,
            Err(e) => {
                tracing::warn!(topic = %topic.id, error = %e, "catch-up: cannot read the map's mission version");
                return false;
            }
        };
        match self.missions.current(topic.id).await {
            Ok(Some(m)) if m.version > stamp => {}
            Ok(_) => return false,
            Err(e) => {
                tracing::warn!(topic = %topic.id, error = %e, "catch-up: cannot read the mission");
                return false;
            }
        }
        if moves_from.is_none() {
            // A map rebuilt after a backfill has the backfill as its latest job.
            match self.jobs.latest_skill_job(topic.id).await {
                Ok(Some(job)) if job.status == JobStatus::Succeeded => {}
                Ok(_) => return false,
                Err(e) => {
                    tracing::warn!(topic = %topic.id, error = %e, "catch-up: cannot read the latest job");
                    return false;
                }
            }
        }
        // Without a key the enqueue would fail after the state moved and the
        // move would be undone: two writes on every poll for nothing.
        if !self.jobs.llm_key_available(topic.user_id).await {
            return false;
        }
        tracing::info!(topic = %topic.id, stamp, "catch-up: the map is older than the mission, queueing a decomposition");
        queue_skill_job(
            &self.jobs,
            self.topics.as_ref(),
            self.events.as_ref(),
            self.clock.as_ref(),
            topic,
            moves_from,
            JobKind::SkillDecomposition,
        )
        .await;
        true
    }
}
