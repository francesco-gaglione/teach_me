use async_trait::async_trait;

use super::RepositoryError;
use crate::evidence::{EvidenceRecord, SessionKind};
use crate::ids::{EvidenceId, LearningRecordId, TopicId, UserId};
use crate::skill::{BranchStatus, Skill, SkillBranch, SkillKey, SkillLevel};
use time::OffsetDateTime;

/// One record placed on one skill by the backfill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordSkill {
    pub record_id: LearningRecordId,
    pub skill_key: SkillKey,
}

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
    /// Saves a decomposition version and proposes it, in ONE transaction: the
    /// topic goes `generating` -> `proposed` with `skills_version = version`,
    /// `skills_proposed_at = proposed_at` and `skills_confirmed_at = NULL`, and
    /// only if that transition applies the rows are written; otherwise nothing
    /// is and it returns `false` (the map is no longer `generating`).
    ///
    /// The rows are an upsert by key, never a delete, so skills and branches
    /// the list does not mention stay as they are. A skill that already exists
    /// gets its `branch_key`, name, description, position and status updated
    /// and keeps level, evidence markers and timestamps (a level changed while
    /// the model was running is not overwritten); a branch that exists gets its
    /// name and position and keeps its status. New ones are inserted as given.
    ///
    /// `mission_version` is the confirmed mission the decomposition was built
    /// from; it is stored in the same transition so the map and its stamp can
    /// never disagree (see [`Self::built_from_mission`]).
    /// [`RepositoryError::MissingParent`] when the topic is not the user's,
    /// [`RepositoryError::Duplicate`] when a key is used twice.
    async fn save_version(
        &self,
        user: UserId,
        topic: TopicId,
        branches: &[SkillBranch],
        version: u32,
        mission_version: u32,
        proposed_at: OffsetDateTime,
    ) -> Result<bool, RepositoryError>;
    /// As [`Self::save_version`] and, in the SAME transaction, gives each
    /// listed record its `skill_key` and the same key to every review card of
    /// that record. Records not listed keep theirs. Nothing is written when
    /// the map is no longer `generating`.
    #[allow(clippy::too_many_arguments)] // save_version's arguments and the assignments
    async fn save_backfill(
        &self,
        user: UserId,
        topic: TopicId,
        branches: &[SkillBranch],
        version: u32,
        mission_version: u32,
        proposed_at: OffsetDateTime,
        assignments: &[RecordSkill],
    ) -> Result<bool, RepositoryError>;
    /// The mission version the stored map was built from; `None` when the
    /// topic has no map yet, has no stamp, or is not the user's. Internal: it
    /// is not part of the API.
    async fn built_from_mission(
        &self,
        user: UserId,
        topic: TopicId,
    ) -> Result<Option<u32>, RepositoryError>;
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
    /// Compare-and-set of the level state, in the spirit of
    /// `EvidenceRepository::insert_for_attempt`: writes `level`, `peak_level`,
    /// `estimated`, `level_changed_at`, `recheck_due_at` and `last_demoted_at` of
    /// `skill` only if the stored skill still has those six values as in
    /// `expected` (the state the decision was computed from). `false`: it
    /// changed meanwhile and nothing was written, the caller must read and
    /// decide again. The rest of the skill is left as stored.
    /// [`RepositoryError::NotFound`] when the skill does not exist.
    async fn update_skill_guarded(
        &self,
        user: UserId,
        topic: TopicId,
        expected: &Skill,
        skill: &Skill,
    ) -> Result<bool, RepositoryError>;
    /// [`RepositoryError::NotFound`] when the branch does not exist.
    async fn set_branch_status(
        &self,
        user: UserId,
        topic: TopicId,
        branch: &SkillKey,
        status: BranchStatus,
    ) -> Result<(), RepositoryError>;
}

/// What a level decision was computed from. `insert_for_attempt` applies the
/// decision only if the skill still looks like this, so two concurrent
/// attempts on one skill can never overwrite each other's level or recheck.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkillBasis {
    pub level: SkillLevel,
    pub peak_level: SkillLevel,
    pub level_changed_at: Option<OffsetDateTime>,
    pub recheck_due_at: Option<OffsetDateTime>,
    pub last_demoted_at: Option<OffsetDateTime>,
    /// Evidence rows on the skill when the history was read: `promote` reads
    /// all of them, so a new row also makes the decision stale.
    pub evidence_count: usize,
}

impl SkillBasis {
    #[must_use]
    pub fn of(skill: &Skill, evidence_count: usize) -> Self {
        Self {
            level: skill.level,
            peak_level: skill.peak_level,
            level_changed_at: skill.level_changed_at,
            recheck_due_at: skill.recheck_due_at,
            last_demoted_at: skill.last_demoted_at,
            evidence_count,
        }
    }
}

/// What `insert_for_attempt` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttemptEvidence {
    /// The evidence row and the new skill state are stored.
    Written,
    /// The attempt already had its row: nothing was written.
    AlreadyRecorded,
    /// The skill changed since `basis` was read: nothing was written, the
    /// caller must read again and decide again.
    Stale,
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
    /// Appends the evidence AND moves the skill, in ONE transaction, only if
    /// no evidence exists yet for `record.attempt_id` ([`AttemptEvidence::AlreadyRecorded`]
    /// otherwise, nothing written, so an attempt can never count twice) and
    /// the stored skill still matches `basis` ([`AttemptEvidence::Stale`]
    /// otherwise, nothing written, the evidence row included).
    /// Only `level`, `peak_level`, `estimated`, `level_changed_at`,
    /// `recheck_due_at` and `last_demoted_at` of `skill` are written; the rest of the skill is left as stored.
    /// [`RepositoryError::RuleViolated`] when `skill.key` is not
    /// `record.skill_key` or the record has no `attempt_id`;
    /// [`RepositoryError::NotFound`] when the skill does not exist (nothing is
    /// stored); the other errors as `insert`.
    async fn insert_for_attempt(
        &self,
        user: UserId,
        record: &EvidenceRecord,
        basis: &SkillBasis,
        skill: &Skill,
    ) -> Result<AttemptEvidence, RepositoryError>;
    /// As [`Self::insert_for_attempt`], for the evidence of a review vote: the
    /// idempotence key is the record's own id (the id of the review log), so a
    /// second write of the same vote is [`AttemptEvidence::AlreadyRecorded`].
    /// [`RepositoryError::RuleViolated`] when the record is not a `review`
    /// source with a `card_id`.
    async fn insert_for_review(
        &self,
        user: UserId,
        record: &EvidenceRecord,
        basis: &SkillBasis,
        skill: &Skill,
    ) -> Result<AttemptEvidence, RepositoryError>;
    /// As [`Self::insert_for_attempt`], for evidence from a chat answer, which
    /// has no attempt: the idempotence key is the record's own id (the id of
    /// the learner's answer, minted by the backend, never by the client), so a second write of the same answer is
    /// [`AttemptEvidence::AlreadyRecorded`].
    /// [`RepositoryError::RuleViolated`] when the record's session is not a chat.
    async fn insert_for_chat(
        &self,
        user: UserId,
        record: &EvidenceRecord,
        basis: &SkillBasis,
        skill: &Skill,
    ) -> Result<AttemptEvidence, RepositoryError>;
    /// Undoes [`Self::insert_for_review`] in ONE transaction: deletes the
    /// review evidence `id` and, when it had lowered the level and the skill
    /// still is as that demotion left it (level `level_after`, `level_changed_at`
    /// and `last_demoted_at` both the evidence's `created_at`), restores level,
    /// `level_changed_at` and `last_demoted_at` from the row. When the skill
    /// moved since, only the row goes. `false`: no such review evidence.
    async fn undo_review(&self, user: UserId, id: EvidenceId) -> Result<bool, RepositoryError>;
    /// When the topic last got `surprise_check` evidence in a session of
    /// `kind`; `None` when it never did. The chat frequency of surprise checks
    /// is derived from this (`skills.md` §7.7), there is no stored field.
    async fn last_surprise_check_at(
        &self,
        user: UserId,
        topic: TopicId,
        kind: SessionKind,
    ) -> Result<Option<OffsetDateTime>, RepositoryError>;
    /// Evidence on one skill, oldest first (`created_at`, then `id`).
    async fn list_for_skill(
        &self,
        user: UserId,
        topic: TopicId,
        skill: &SkillKey,
    ) -> Result<Vec<EvidenceRecord>, RepositoryError>;
}
