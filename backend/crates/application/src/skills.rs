//! Skill map use cases: read the map of a topic and confirm its decomposition
//! (`docs/contracts/skills.md` §3-§5, §8, §10).

use std::sync::Arc;

use domain::skill::FLAT_BRANCH_KEY;
use domain::{
    BranchStatus, IssueKind, Skill, SkillBranch, SkillKey, SkillRepository, SkillStatus,
    SkillStructure, SkillsState, TargetLevel, Topic, TopicCompletion, TopicEvent,
    TopicEventPayload, TopicEventPublisher, TopicId, TopicMode, TopicRepository, UserId,
    ValidationIssue, all_at_target,
};

use crate::error::{AppError, ConflictReason};
use crate::time_util::now_millis;
use domain::Clock;

/// The only version the decomposition has for now: a new one comes with a
/// confirmed mission change, which is not built yet.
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

/// `SkillMap.final_assessment.status`. Only what can be derived from the
/// stored data: there is no stored assessment outcome yet, so `cooldown` and
/// `passed` do not appear.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinalAssessmentStatus {
    Locked,
    Available,
}

impl FinalAssessmentStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Locked => "locked",
            Self::Available => "available",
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
    pub branches: Vec<BranchView>,
    pub final_assessment: FinalAssessmentStatus,
}

/// Skill map use cases.
pub struct SkillService {
    topics: Arc<dyn TopicRepository>,
    skills: Arc<dyn SkillRepository>,
    events: Arc<dyn TopicEventPublisher>,
    clock: Arc<dyn Clock>,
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
        }
    }

    /// A pure read: it never starts the decomposition. A topic without one
    /// answers `generating` with no branches.
    pub async fn map(&self, user: UserId, topic_id: TopicId) -> Result<SkillMapView, AppError> {
        let topic = self.topic(user, topic_id).await?;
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
        if topic.skills_state != SkillsState::Proposed || version != FIRST_VERSION {
            return Err(AppError::Conflict(ConflictReason::SkillsNotOpen));
        }
        self.topics
            .update_skills_state(user, topic_id, SkillsState::Confirmed)
            .await?;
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
        Ok(build_map(topic, &branches))
    }
}

fn build_map(topic: &Topic, branches: &[SkillBranch]) -> SkillMapView {
    let target = topic.target_level;
    let (status, version) = match topic.skills_state {
        SkillsState::None | SkillsState::Generating => (MapStatus::Generating, None),
        SkillsState::Proposed => (MapStatus::Proposed, Some(FIRST_VERSION)),
        SkillsState::Confirmed => (MapStatus::Confirmed, Some(FIRST_VERSION)),
    };
    let structure = match branches {
        [only] if only.key.as_str() == FLAT_BRANCH_KEY => SkillStructure::Flat,
        [] => SkillStructure::Flat,
        _ => SkillStructure::Tree,
    };
    let all_skills: Vec<Skill> = branches.iter().flat_map(|b| b.skills.clone()).collect();
    let final_assessment = if all_at_target(&all_skills, target.level()) {
        FinalAssessmentStatus::Available
    } else {
        FinalAssessmentStatus::Locked
    };
    SkillMapView {
        topic_id: topic.id,
        version,
        status,
        structure,
        tutoring_mode: topic.tutoring_mode,
        target_level: target,
        completion: topic.completion,
        branches: branches.iter().map(|b| branch_view(b, target)).collect(),
        final_assessment,
    }
}

fn branch_view(branch: &SkillBranch, target: TargetLevel) -> BranchView {
    let skills: Vec<SkillView> = branch
        .skills
        .iter()
        .map(|s| skill_view(s, target))
        .collect();
    let active: Vec<&SkillView> = skills
        .iter()
        .filter(|s| s.skill.status == SkillStatus::Active)
        .collect();
    let average_percent = if active.is_empty() {
        0
    } else {
        let sum: u32 = active.iter().map(|s| u32::from(s.percent)).sum();
        let n = u32::try_from(active.len()).unwrap_or(u32::MAX);
        // Integer round-half-up of sum / n; at most 100 by construction.
        u8::try_from((2 * sum + n) / (2 * n)).unwrap_or(100)
    };
    // Lowest level wins; `min_by_key` keeps the first of equals, and the
    // skills come in `position` order.
    let weakest_skill_key = active
        .iter()
        .min_by_key(|s| s.skill.level)
        .map(|s| s.skill.key.clone());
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
