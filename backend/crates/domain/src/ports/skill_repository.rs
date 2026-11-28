use async_trait::async_trait;

use super::RepositoryError;
use crate::evidence::EvidenceRecord;
use crate::ids::{TopicId, UserId};
use crate::skill::{BranchStatus, Skill, SkillBranch, SkillKey};

/// Branches and skills of a topic (`docs/contracts/skills.md` §4-§5).
///
/// Every method is scoped to `user`: a topic that is not the user's behaves as
/// if it did not exist. Branch and skill keys share one key space per topic.
#[async_trait]
pub trait SkillRepository: Send + Sync {
    /// Replaces the whole decomposition of the topic in one transaction, so a
    /// regenerated proposal never leaves a mix of old and new rows. Evidence is
    /// kept. [`RepositoryError::MissingParent`] when the topic is not the
    /// user's, [`RepositoryError::Duplicate`] when a key is used twice.
    async fn replace_tree(
        &self,
        user: UserId,
        topic: TopicId,
        branches: &[SkillBranch],
    ) -> Result<(), RepositoryError>;
    /// Branches by `position`, each with its skills by `position`. Empty when
    /// the topic has no decomposition or is not the user's.
    async fn branches(
        &self,
        user: UserId,
        topic: TopicId,
    ) -> Result<Vec<SkillBranch>, RepositoryError>;
    /// Writes the stored state of the skill (name, description, position,
    /// status, levels, `estimated` and the three timestamps). Never moves it to
    /// another branch and ignores `last_checked_at`, which is derived from the
    /// evidence. [`RepositoryError::NotFound`] when the skill does not exist.
    async fn update_skill(
        &self,
        user: UserId,
        topic: TopicId,
        skill: &Skill,
    ) -> Result<(), RepositoryError>;
    /// [`RepositoryError::NotFound`] when the branch does not exist.
    async fn set_branch_status(
        &self,
        user: UserId,
        topic: TopicId,
        branch: &SkillKey,
        status: BranchStatus,
    ) -> Result<(), RepositoryError>;
}

/// Evidence on skills (`docs/contracts/skills.md` §6). Append-only.
#[async_trait]
pub trait EvidenceRepository: Send + Sync {
    /// Does not check that `skill_key` is in the topic's current tree: keys
    /// are plain values so the history survives a re-decomposition. The
    /// application layer must validate the key before inserting.
    ///
    /// [`RepositoryError::MissingParent`] when the topic is not the user's,
    /// [`RepositoryError::Duplicate`] when the id is already stored,
    /// [`RepositoryError::RuleViolated`] for a review-kind session that
    /// carries an id (reviews have none).
    async fn insert(&self, user: UserId, record: &EvidenceRecord) -> Result<(), RepositoryError>;
    /// Evidence on one skill, oldest first (`created_at`, then `id`).
    async fn list_for_skill(
        &self,
        user: UserId,
        topic: TopicId,
        skill: &SkillKey,
    ) -> Result<Vec<EvidenceRecord>, RepositoryError>;
}
