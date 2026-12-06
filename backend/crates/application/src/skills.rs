//! Skill map use cases: read the map of a topic and confirm its decomposition
//! (`docs/contracts/skills.md` §3-§5, §8, §10).

use std::sync::Arc;

use domain::{
    BranchStatus, FinalAvailability, IssueKind, Skill, SkillBranch, SkillKey, SkillRepository,
    SkillStatus, SkillStructure, SkillsState, TargetLevel, Topic, TopicCompletion, TopicEvent,
    TopicEventPayload, TopicEventPublisher, TopicId, TopicMode, TopicRepository, UserId,
    ValidationIssue, final_availability,
};

use crate::error::{AppError, ConflictReason};
use crate::time_util::now_millis;
use domain::Clock;
use time::OffsetDateTime;

/// The version of a first decomposition; a confirmed mission change saves the
/// previous version + 1 (`skill_job`).
pub const FIRST_VERSION: u32 = 1;

/// What the map says about the decomposition (`SkillMap.status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapStatus {
    /// No decomposition yet, or one being generated.
    Generating,
    Proposed,
    Confirmed,
}

impl MapStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Generating => "generating",
            Self::Proposed => "proposed",
            Self::Confirmed => "confirmed",
        }
    }
}

/// `SkillMap.final_assessment.status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinalAssessmentStatus {
    Locked,
    Available,
    Cooldown,
    Passed,
}

impl FinalAssessmentStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Locked => "locked",
            Self::Available => "available",
            Self::Cooldown => "cooldown",
            Self::Passed => "passed",
        }
    }
}

/// A skill with the values the contract derives from its level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillView {
    pub skill: Skill,
    /// `round(100 x min(level, target) / target)`, halves rounded up.
    pub percent: u8,
    pub below_target: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchView {
    pub key: SkillKey,
    pub name: String,
    pub position: u32,
    pub status: BranchStatus,
    /// Mean of the `percent` of the active skills; 0 when there are none.
    pub average_percent: u8,
    pub weakest_skill_key: Option<SkillKey>,
    pub skills: Vec<SkillView>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillMapView {
    pub topic_id: TopicId,
    /// `None` while there is no decomposition to speak of.
    pub version: Option<u32>,
    pub status: MapStatus,
    pub structure: SkillStructure,
    pub tutoring_mode: TopicMode,
    pub target_level: TargetLevel,
    pub completion: TopicCompletion,
    /// Mean of the `percent` of every active skill of every branch (same
    /// formula as the branch's); 0 when there are none.
    pub average_percent: u8,
    pub branches: Vec<BranchView>,
    pub final_assessment: FinalAssessmentStatus,
    /// End of the cooldown, only when `final_assessment` is `Cooldown`.
    pub final_assessment_available_at: Option<OffsetDateTime>,
    /// The latest `skill_decomposition` or `skill_backfill` job while `status` is `generating`
    /// (a failed one too, so the app can offer the retry), else `None`.
    pub job_id: Option<domain::JobId>,
    pub proposed_at: Option<OffsetDateTime>,
    pub confirmed_at: Option<OffsetDateTime>,
}

/// Skill map use cases.
pub struct SkillService {
    topics: Arc<dyn TopicRepository>,
    skills: Arc<dyn SkillRepository>,
    events: Arc<dyn TopicEventPublisher>,
    clock: Arc<dyn Clock>,
    jobs: Option<Arc<crate::JobService>>,
    catch_up: Option<Arc<crate::DecompositionCatchUp>>,
    /// Where the assessments are read (cooldown, `passed`); `None` shows none.
    lessons: Option<Arc<dyn domain::LessonRepository>>,
    /// The assessments held in chat count as the lesson ones do.
    chat_assessments: Option<Arc<dyn domain::TutorSessionRepository>>,
}

impl SkillService {
    #[must_use]
    pub fn new(
        topics: Arc<dyn TopicRepository>,
        skills: Arc<dyn SkillRepository>,
        events: Arc<dyn TopicEventPublisher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            topics,
            skills,
            events,
            clock,
            jobs: None,
            catch_up: None,
            lessons: None,
            chat_assessments: None,
        }
    }

    /// Lets the map read the finished chat assessments too.
    #[must_use]
    pub fn with_chat_assessments(
        mut self,
        sessions: Arc<dyn domain::TutorSessionRepository>,
    ) -> Self {
        self.chat_assessments = Some(sessions);
        self
    }

    /// Lets the map read the stored assessments: the final assessment's
    /// `passed` and its cooldown.
    #[must_use]
    pub fn with_assessments(mut self, lessons: Arc<dyn domain::LessonRepository>) -> Self {
        self.lessons = Some(lessons);
        self
    }

    /// Lets the map say which job is generating the decomposition.
    #[must_use]
    pub fn with_jobs(mut self, jobs: Arc<crate::JobService>) -> Self {
        self.jobs = Some(jobs);
        self
    }

    /// Lets a read queue the decomposition of a map older than the confirmed
    /// mission (the only write a read can make, `skills.md` §3).
    #[must_use]
    pub fn with_catch_up(mut self, catch_up: Arc<crate::DecompositionCatchUp>) -> Self {
        self.catch_up = Some(catch_up);
        self
    }

    /// The one write of a read is the catch-up: `skill_backfill` once for a
    /// ready topic with no map, a decomposition for a map built from an older
    /// mission. A topic without a map answers `generating` with no branches.
    pub async fn map(&self, user: UserId, topic_id: TopicId) -> Result<SkillMapView, AppError> {
        let mut topic = self.topic(user, topic_id).await?;
        if let Some(catch_up) = &self.catch_up
            && catch_up.run(&topic, true, true).await
        {
            topic = self.topic(user, topic_id).await?;
        }
        self.view(&topic).await
    }

    /// Confirms the proposed decomposition. `version` is the raw request
    /// value (`None` when absent or not a positive integer).
    pub async fn confirm(
        &self,
        user: UserId,
        topic_id: TopicId,
        version: Option<u32>,
    ) -> Result<SkillMapView, AppError> {
        let topic = self.topic(user, topic_id).await?;
        let version = version.ok_or_else(|| {
            AppError::validation(ValidationIssue::new("version", IssueKind::Invalid))
        })?;
        // Nothing to confirm (none, generating, already confirmed) and a
        // version that is not the open one are the same answer.
        if topic.skills_state != SkillsState::Proposed || topic.skills_version != Some(version) {
            return Err(AppError::Conflict(ConflictReason::SkillsNotOpen));
        }
        // The check above can be stale: the write applies only if the map is
        // still `proposed`, so a concurrent confirmation gets the same 409.
        let now = self.clock.now();
        // The write checks the version too: a newer one may have replaced the
        // open version since the read.
        let applied = self
            .topics
            .confirm_skills(user, topic_id, version, now)
            .await?;
        if !applied {
            return Err(AppError::Conflict(ConflictReason::SkillsNotOpen));
        }
        let fresh = self.topic(user, topic_id).await?;
        self.events.publish(TopicEvent {
            topic_id,
            at: now_millis(self.clock.as_ref()),
            payload: TopicEventPayload::TopicUpdated(fresh.clone()),
        });
        self.view(&fresh).await
    }

    async fn topic(&self, user: UserId, id: TopicId) -> Result<Topic, AppError> {
        self.topics.get(user, id).await?.ok_or(AppError::NotFound)
    }

    async fn view(&self, topic: &Topic) -> Result<SkillMapView, AppError> {
        let branches = self.skills.branches(topic.user_id, topic.id).await?;
        // Standard mode has assessments too: the final one is optional.
        let assessments = match &self.lessons {
            Some(lessons) => lessons.assessments(topic.user_id, topic.id).await?,
            None => Vec::new(),
        };
        let chat = match &self.chat_assessments {
            Some(sessions) => {
                sessions
                    .finished_assessments(topic.user_id, topic.id)
                    .await?
            }
            None => Vec::new(),
        };
        let mut view = build_map(topic, &branches, &assessments, &chat, self.clock.now());
        if view.status == MapStatus::Generating
            && let Some(jobs) = &self.jobs
        {
            view.job_id = jobs.latest_skill_job(topic.id).await?.map(|j| j.id);
        }
        Ok(view)
    }
}

fn build_map(
    topic: &Topic,
    branches: &[SkillBranch],
    assessments: &[domain::AssessmentLesson],
    chat: &[domain::TutorSession],
    now: OffsetDateTime,
) -> SkillMapView {
    let target = topic.target_level;
    let (status, version) = match topic.skills_state {
        SkillsState::None | SkillsState::Generating => (MapStatus::Generating, None),
        SkillsState::Proposed => (MapStatus::Proposed, topic.skills_version),
        SkillsState::Confirmed => (MapStatus::Confirmed, topic.skills_version),
    };
    // History branches (every skill retired) are stored but not returned.
    let shown: Vec<&SkillBranch> = branches
        .iter()
        .filter(|b| b.skills.iter().any(|s| s.status == SkillStatus::Active))
        .collect();
    let structure = crate::plan_skills::structure_of(branches);
    let mut failed = domain::failed_assessments(assessments);
    failed.extend(domain::failed_chat_assessments(chat));
    let availability = final_availability(
        topic.tutoring_mode,
        topic.skills_state == SkillsState::Confirmed,
        branches,
        target,
        &failed,
        now,
    );
    // A completed socratic topic has no next step to start: `start` would
    // answer `not_next_step`, so the map does not offer it.
    let availability = if topic.tutoring_mode == TopicMode::Socratic
        && topic.completion == TopicCompletion::Completed
    {
        FinalAvailability::Locked
    } else {
        availability
    };
    let (final_assessment, final_assessment_available_at) = match availability {
        // Sticky: a passed final assessment wins over everything else (§3).
        _ if domain::final_assessment_passed(assessments)
            || domain::final_chat_assessment_passed(chat) =>
        {
            (FinalAssessmentStatus::Passed, None)
        }
        FinalAvailability::Locked => (FinalAssessmentStatus::Locked, None),
        FinalAvailability::Available => (FinalAssessmentStatus::Available, None),
        FinalAvailability::Cooldown { available_at } => {
            (FinalAssessmentStatus::Cooldown, Some(available_at))
        }
    };
    let branches: Vec<BranchView> = shown.into_iter().map(|b| branch_view(b, target)).collect();
    let average_percent = mean_percent(
        branches
            .iter()
            .flat_map(|b| &b.skills)
            .filter(|s| s.skill.status == SkillStatus::Active)
            .map(|s| s.percent),
    );
    SkillMapView {
        topic_id: topic.id,
        version,
        status,
        structure,
        tutoring_mode: topic.tutoring_mode,
        target_level: target,
        completion: topic.completion,
        average_percent,
        branches,
        final_assessment,
        final_assessment_available_at,
        job_id: None,
        // The stored stamps belong to the previous version while a new one is
        // generated; the read model hides them (`skills.md` §3).
        proposed_at: stamp(status, topic.skills_proposed_at),
        confirmed_at: stamp(status, topic.skills_confirmed_at),
    }
}

fn stamp(status: MapStatus, at: Option<OffsetDateTime>) -> Option<OffsetDateTime> {
    if status == MapStatus::Generating {
        None
    } else {
        at
    }
}

fn branch_view(branch: &SkillBranch, target: TargetLevel) -> BranchView {
    let mut skills: Vec<SkillView> = branch
        .skills
        .iter()
        .map(|s| skill_view(s, target))
        .collect();
    // Retired skills come after the active ones; the sort is stable, so each
    // group keeps its `position` order.
    skills.sort_by_key(|s| s.skill.status == SkillStatus::Retired);
    let active: Vec<&SkillView> = skills
        .iter()
        .filter(|s| s.skill.status == SkillStatus::Active)
        .collect();
    let average_percent = mean_percent(active.iter().map(|s| s.percent));
    let weakest_skill_key = branch.weakest_active_skill().map(|s| s.key.clone());
    BranchView {
        key: branch.key.clone(),
        name: branch.name.clone(),
        position: branch.position,
        status: branch.status,
        average_percent,
        weakest_skill_key,
        skills,
    }
}

/// Integer round-half-up mean of skill percents; 0 for none. The one formula
/// behind both the branch and the map average.
fn mean_percent(percents: impl Iterator<Item = u8>) -> u8 {
    let (sum, n) = percents.fold((0u32, 0u32), |(s, n), p| (s + u32::from(p), n + 1));
    if n == 0 {
        return 0;
    }
    // At most 100 by construction.
    u8::try_from((2 * sum + n) / (2 * n)).unwrap_or(100)
}

fn skill_view(skill: &Skill, target: TargetLevel) -> SkillView {
    let goal = u32::from(target.get());
    let reached = u32::from(skill.level.get()).min(goal);
    // Integer round-half-up of 100 x reached / goal.
    let percent = u8::try_from((200 * reached + goal) / (2 * goal)).unwrap_or(100);
    SkillView {
        skill: skill.clone(),
        percent,
        below_target: skill.status == SkillStatus::Active && skill.level < target.level(),
    }
}
