//! Skills of a topic (socratic mode, `docs/contracts/skills.md` §2-§5).
//!
//! Only the shape lives here: keys, levels and the tree rules. Evidence, level
//! rules and the derived branch figures (average, weakest skill) come later.

use std::collections::HashSet;
use std::fmt;

use time::OffsetDateTime;

use crate::topic::TopicTitle;
use crate::validation::{IssueKind, ValidationIssue, normalize_text};

pub const SKILL_KEY_MAX_CHARS: usize = 40;
pub const SKILL_NAME_MAX_CHARS: usize = 80;
pub const SKILL_DESCRIPTION_MAX_CHARS: usize = 300;
pub const MAX_LEVEL: u8 = 5;
/// Key of the only branch of a flat structure.
pub const FLAT_BRANCH_KEY: &str = "main";

pub const FLAT_SKILLS: std::ops::RangeInclusive<usize> = 4..=10;
pub const TREE_BRANCHES: std::ops::RangeInclusive<usize> = 2..=5;
pub const BRANCH_SKILLS: std::ops::RangeInclusive<usize> = 3..=8;

/// Identifier of a skill or a branch within a topic: `[a-z0-9_]{1,40}`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SkillKey(String);

impl SkillKey {
    /// Strict: no trimming or case folding, the key is an identifier.
    pub fn parse(raw: &str) -> Result<Self, ValidationIssue> {
        let len = raw.chars().count();
        if len == 0 {
            return Err(ValidationIssue::new("key", IssueKind::Empty));
        }
        if len > SKILL_KEY_MAX_CHARS {
            return Err(ValidationIssue::new("key", IssueKind::TooLong));
        }
        if !raw
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            return Err(ValidationIssue::new("key", IssueKind::Invalid));
        }
        Ok(Self(raw.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SkillKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Mastery level, 0-5. The inner value is private so no other number exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SkillLevel(u8);

impl SkillLevel {
    pub const ZERO: Self = Self(0);

    pub fn new(value: u8) -> Result<Self, ValidationIssue> {
        if value > MAX_LEVEL {
            return Err(ValidationIssue::new("level", IssueKind::OutOfRange));
        }
        Ok(Self(value))
    }

    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}

/// Level a topic aims at: 4 or 5 only (`folders-topics.md` §1). Default 4.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TargetLevel {
    #[default]
    Four,
    Five,
}

impl TargetLevel {
    pub fn parse(value: u8) -> Result<Self, ValidationIssue> {
        match value {
            4 => Ok(Self::Four),
            5 => Ok(Self::Five),
            _ => Err(ValidationIssue::new("target_level", IssueKind::OutOfRange)),
        }
    }

    #[must_use]
    pub const fn get(self) -> u8 {
        match self {
            Self::Four => 4,
            Self::Five => 5,
        }
    }

    #[must_use]
    pub const fn level(self) -> SkillLevel {
        SkillLevel(self.get())
    }
}

/// Progress of a branch (§4). Stored: "branches already `passed` stay `passed`".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchStatus {
    NotStarted,
    Diagnosing,
    Learning,
    AssessmentReady,
    Passed,
}

impl BranchStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotStarted => "not_started",
            Self::Diagnosing => "diagnosing",
            Self::Learning => "learning",
            Self::AssessmentReady => "assessment_ready",
            Self::Passed => "passed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillStatus {
    Active,
    Retired,
}

impl SkillStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Retired => "retired",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkillStructure {
    Flat,
    Tree,
}

impl SkillStructure {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Flat => "flat",
            Self::Tree => "tree",
        }
    }
}

/// What the decomposition step proposes for one skill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillDraft {
    pub key: String,
    pub name: String,
    pub description: String,
}

/// What the decomposition step proposes for one branch of a tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchDraft {
    pub key: String,
    pub name: String,
    pub skills: Vec<SkillDraft>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    pub key: SkillKey,
    pub branch_key: SkillKey,
    pub name: String,
    pub description: String,
    /// Order within the branch, from 0.
    pub position: u32,
    pub status: SkillStatus,
    pub level: SkillLevel,
    /// Highest level ever gained, never an estimate.
    pub peak_level: SkillLevel,
    /// True while the level comes from the estimate of existing topics.
    pub estimated: bool,
    /// Last evidence with result pass or fail, reviews excluded. Derived from
    /// the evidence by the repository: never written through the skill.
    pub last_checked_at: Option<OffsetDateTime>,
    pub level_changed_at: Option<OffsetDateTime>,
    /// Recheck after an explanation (§7.6).
    pub recheck_due_at: Option<OffsetDateTime>,
    /// Internal (§5): anchors the one-demotion-per-day rule (§7.3).
    pub last_demoted_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillBranch {
    pub key: SkillKey,
    pub name: String,
    /// Order among the branches, from 0.
    pub position: u32,
    pub status: BranchStatus,
    pub skills: Vec<Skill>,
}

impl SkillBranch {
    /// The `active` skill with the lowest level; the first by position on a
    /// tie (skills are stored in position order). The one rule behind the
    /// map's `weakest_skill_key` and the final assessment's weakest skill.
    #[must_use]
    pub fn weakest_active_skill(&self) -> Option<&Skill> {
        self.skills
            .iter()
            .filter(|s| s.status == SkillStatus::Active)
            .min_by_key(|s| s.level)
    }
}

/// The weakest active skill of every branch that has active skills, as
/// `(branch key, skill key)` in branch order: the skills a final assessment
/// asks about (`skills.md` §7.8).
#[must_use]
pub fn weakest_per_branch(branches: &[SkillBranch]) -> Vec<(SkillKey, SkillKey)> {
    branches
        .iter()
        .filter_map(|b| Some((b.key.clone(), b.weakest_active_skill()?.key.clone())))
        .collect()
}

/// The validated decomposition of a topic: branches in order, each with its
/// skills in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillTree {
    structure: SkillStructure,
    branches: Vec<SkillBranch>,
}

impl SkillTree {
    /// Flat structure: 4-10 skills under the implicit branch `main`, named
    /// after the topic (truncated to 80 characters).
    pub fn flat(title: &TopicTitle, skills: Vec<SkillDraft>) -> Result<Self, ValidationIssue> {
        check_count("skills", skills.len(), &FLAT_SKILLS)?;
        let name: String = title.as_str().chars().take(SKILL_NAME_MAX_CHARS).collect();
        // The cut can land right after a space; names never end in whitespace.
        let name = name.trim_end().to_owned();
        let draft = BranchDraft {
            key: FLAT_BRANCH_KEY.to_owned(),
            name,
            skills,
        };
        let branches = build_branches(vec![draft])?;
        Ok(Self {
            structure: SkillStructure::Flat,
            branches,
        })
    }

    /// Tree structure: 2-5 branches with 3-8 skills each. The order of the
    /// input is the `position`.
    pub fn tree(branches: Vec<BranchDraft>) -> Result<Self, ValidationIssue> {
        check_count("branches", branches.len(), &TREE_BRANCHES)?;
        for branch in &branches {
            check_count("skills", branch.skills.len(), &BRANCH_SKILLS)?;
        }
        Ok(Self {
            structure: SkillStructure::Tree,
            branches: build_branches(branches)?,
        })
    }

    #[must_use]
    pub const fn structure(&self) -> SkillStructure {
        self.structure
    }

    #[must_use]
    pub fn branches(&self) -> &[SkillBranch] {
        &self.branches
    }
}

fn check_count(
    field: &'static str,
    n: usize,
    allowed: &std::ops::RangeInclusive<usize>,
) -> Result<(), ValidationIssue> {
    if n < *allowed.start() {
        Err(ValidationIssue::new(field, IssueKind::TooShort))
    } else if n > *allowed.end() {
        Err(ValidationIssue::new(field, IssueKind::TooMany))
    } else {
        Ok(())
    }
}

/// Keys are unique across all branches and skills of the topic.
fn build_branches(drafts: Vec<BranchDraft>) -> Result<Vec<SkillBranch>, ValidationIssue> {
    // One namespace for branches and skills: both are addressed by key alone.
    let mut keys = HashSet::new();
    let mut branches = Vec::with_capacity(drafts.len());
    for (b, draft) in drafts.into_iter().enumerate() {
        let key = SkillKey::parse(&draft.key)?;
        if !keys.insert(key.clone()) {
            return Err(ValidationIssue::new("key", IssueKind::Duplicate));
        }
        let name = normalize_text(&draft.name, SKILL_NAME_MAX_CHARS, "name")?;
        let mut skills = Vec::with_capacity(draft.skills.len());
        for (s, skill) in draft.skills.into_iter().enumerate() {
            let skill_key = SkillKey::parse(&skill.key)?;
            if !keys.insert(skill_key.clone()) {
                return Err(ValidationIssue::new("key", IssueKind::Duplicate));
            }
            skills.push(Skill {
                key: skill_key,
                branch_key: key.clone(),
                name: normalize_text(&skill.name, SKILL_NAME_MAX_CHARS, "name")?,
                description: normalize_text(
                    &skill.description,
                    SKILL_DESCRIPTION_MAX_CHARS,
                    "description",
                )?,
                position: u32::try_from(s).unwrap_or(u32::MAX),
                status: SkillStatus::Active,
                level: SkillLevel::ZERO,
                peak_level: SkillLevel::ZERO,
                estimated: false,
                last_checked_at: None,
                level_changed_at: None,
                recheck_due_at: None,
                last_demoted_at: None,
            });
        }
        branches.push(SkillBranch {
            key,
            name,
            position: u32::try_from(b).unwrap_or(u32::MAX),
            status: BranchStatus::NotStarted,
            skills,
        });
    }
    Ok(branches)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sk(key: &str) -> SkillDraft {
        SkillDraft {
            key: key.into(),
            name: format!("Skill {key}"),
            description: "does a thing".into(),
        }
    }
    fn skills(prefix: &str, n: usize) -> Vec<SkillDraft> {
        (0..n).map(|i| sk(&format!("{prefix}{i}"))).collect()
    }
    fn branch(key: &str, n: usize) -> BranchDraft {
        BranchDraft {
            key: key.into(),
            name: key.into(),
            skills: skills(key, n),
        }
    }
    fn title(s: &str) -> TopicTitle {
        TopicTitle::parse(s).unwrap()
    }

    #[test]
    fn key_accepts_valid_and_rejects_invalid() {
        assert!(SkillKey::parse("a_1").is_ok());
        assert!(SkillKey::parse(&"a".repeat(40)).is_ok());
        let issue = |s: &str| SkillKey::parse(s).unwrap_err().issue;
        assert_eq!(issue(""), IssueKind::Empty);
        assert_eq!(issue(&"a".repeat(41)), IssueKind::TooLong);
        assert_eq!(issue("Abc"), IssueKind::Invalid);
        assert_eq!(issue("a-b"), IssueKind::Invalid);
        assert_eq!(issue(" a"), IssueKind::Invalid);
        assert_eq!(issue("é"), IssueKind::Invalid);
    }

    #[test]
    fn level_is_bounded() {
        assert_eq!(SkillLevel::new(0).unwrap().get(), 0);
        assert_eq!(SkillLevel::new(5).unwrap().get(), 5);
        assert_eq!(SkillLevel::new(6).unwrap_err().issue, IssueKind::OutOfRange);
    }

    #[test]
    fn flat_accepts_4_to_10_skills() {
        for n in [4, 10] {
            let tree = SkillTree::flat(&title("Rust"), skills("s", n)).unwrap();
            assert_eq!(tree.structure(), SkillStructure::Flat);
            assert_eq!(tree.branches().len(), 1);
            assert_eq!(tree.branches()[0].key.as_str(), "main");
            assert_eq!(tree.branches()[0].skills.len(), n);
            assert_eq!(tree.branches()[0].skills[n - 1].position as usize, n - 1);
        }
    }

    #[test]
    fn flat_rejects_wrong_counts() {
        let few = SkillTree::flat(&title("Rust"), skills("s", 3)).unwrap_err();
        assert_eq!(few.issue, IssueKind::TooShort);
        let many = SkillTree::flat(&title("Rust"), skills("s", 11)).unwrap_err();
        assert_eq!(many.issue, IssueKind::TooMany);
    }

    #[test]
    fn flat_branch_name_is_the_title_truncated() {
        let long = "x".repeat(100);
        let tree = SkillTree::flat(&title(&long), skills("s", 4)).unwrap();
        assert_eq!(tree.branches()[0].name.chars().count(), 80);
    }

    #[test]
    fn tree_accepts_valid_shape_and_orders_branches() {
        let tree = SkillTree::tree(vec![branch("a", 3), branch("b", 8)]).unwrap();
        assert_eq!(tree.structure(), SkillStructure::Tree);
        assert_eq!(tree.branches()[1].position, 1);
        assert_eq!(tree.branches()[1].skills[0].branch_key.as_str(), "b");
        assert!(SkillTree::tree((0..5).map(|i| branch(&format!("b{i}"), 3)).collect()).is_ok());
    }

    #[test]
    fn tree_rejects_wrong_branch_or_skill_counts() {
        let one = SkillTree::tree(vec![branch("a", 3)]).unwrap_err();
        assert_eq!(one.issue, IssueKind::TooShort);
        let six = SkillTree::tree((0..6).map(|i| branch(&format!("b{i}"), 3)).collect());
        assert_eq!(six.unwrap_err().issue, IssueKind::TooMany);
        let thin = SkillTree::tree(vec![branch("a", 3), branch("b", 2)]).unwrap_err();
        assert_eq!(thin.issue, IssueKind::TooShort);
        let fat = SkillTree::tree(vec![branch("a", 3), branch("b", 9)]).unwrap_err();
        assert_eq!(fat.issue, IssueKind::TooMany);
    }

    #[test]
    fn keys_are_unique_across_the_topic() {
        let dup_skill = SkillTree::flat(&title("Rust"), vec![sk("a"), sk("b"), sk("c"), sk("a")]);
        assert_eq!(dup_skill.unwrap_err().issue, IssueKind::Duplicate);
        // Same skill key in two different branches.
        let mut b = branch("b", 3);
        b.skills[0].key = "a0".into();
        let dup_across = SkillTree::tree(vec![branch("a", 3), b]);
        assert_eq!(dup_across.unwrap_err().issue, IssueKind::Duplicate);
        let dup_branch = SkillTree::tree(vec![branch("a", 3), {
            let mut b = branch("b", 3);
            b.key = "a".into();
            b
        }]);
        assert_eq!(dup_branch.unwrap_err().issue, IssueKind::Duplicate);
    }

    #[test]
    fn text_fields_are_validated() {
        let mut bad = skills("s", 4);
        bad[0].name = "  ".into();
        assert_eq!(
            SkillTree::flat(&title("Rust"), bad).unwrap_err().issue,
            IssueKind::Empty
        );
        let mut long = skills("s", 4);
        long[1].description = "d".repeat(301);
        let err = SkillTree::flat(&title("Rust"), long).unwrap_err();
        assert_eq!((err.field, err.issue), ("description", IssueKind::TooLong));
        let mut bad_key = skills("s", 4);
        bad_key[2].key = "Bad Key".into();
        assert_eq!(
            SkillTree::flat(&title("Rust"), bad_key).unwrap_err().issue,
            IssueKind::Invalid
        );
    }

    #[test]
    fn skill_key_cannot_clash_with_a_branch_key() {
        let mut b = branch("b", 3);
        b.skills[0].key = "a".into();
        let err = SkillTree::tree(vec![branch("a", 3), b]).unwrap_err();
        assert_eq!(err.issue, IssueKind::Duplicate);
        // Branch declared after the skill it clashes with.
        let mut first = branch("a", 3);
        first.skills[0].key = "b".into();
        let err = SkillTree::tree(vec![first, branch("b", 3)]).unwrap_err();
        assert_eq!(err.issue, IssueKind::Duplicate);
    }

    #[test]
    fn flat_skill_cannot_be_keyed_main() {
        let mut drafts = skills("s", 4);
        drafts[1].key = "main".into();
        let err = SkillTree::flat(&title("Rust"), drafts).unwrap_err();
        assert_eq!(err.issue, IssueKind::Duplicate);
    }

    #[test]
    fn flat_branch_name_never_ends_in_whitespace() {
        let raw = format!("{} {}", "x".repeat(79), "y".repeat(20));
        let tree = SkillTree::flat(&title(&raw), skills("s", 4)).unwrap();
        assert_eq!(tree.branches()[0].name, "x".repeat(79));
    }

    #[test]
    fn branch_name_is_validated() {
        let with_name = |name: &str| {
            let mut b = branch("a", 3);
            b.name = name.into();
            SkillTree::tree(vec![b, branch("b", 3)])
        };
        assert_eq!(with_name("").unwrap_err().issue, IssueKind::Empty);
        assert_eq!(
            with_name(&"n".repeat(81)).unwrap_err().issue,
            IssueKind::TooLong
        );
        assert!(with_name(&"n".repeat(80)).is_ok());
    }

    #[test]
    fn skill_name_is_limited_to_80_chars() {
        let mut d = skills("s", 4);
        d[0].name = "n".repeat(81);
        let err = SkillTree::flat(&title("Rust"), d).unwrap_err();
        assert_eq!((err.field, err.issue), ("name", IssueKind::TooLong));
    }

    #[test]
    fn names_and_descriptions_are_trimmed() {
        let mut d = skills("s", 4);
        d[0].name = "  Name \n".into();
        d[0].description = "\t desc  ".into();
        let tree = SkillTree::flat(&title("Rust"), d).unwrap();
        assert_eq!(tree.branches()[0].skills[0].name, "Name");
        assert_eq!(tree.branches()[0].skills[0].description, "desc");
        let mut b = branch("a", 3);
        b.name = "  Branch ".into();
        let tree = SkillTree::tree(vec![b, branch("b", 3)]).unwrap();
        assert_eq!(tree.branches()[0].name, "Branch");
    }

    #[test]
    fn tree_rejects_an_invalid_branch_key() {
        let mut b = branch("b", 3);
        b.key = "Bad-Key".into();
        let err = SkillTree::tree(vec![branch("a", 3), b]).unwrap_err();
        assert_eq!((err.field, err.issue), ("key", IssueKind::Invalid));
    }

    #[test]
    fn counts_are_checked_before_keys() {
        // Too few skills AND an invalid key: the count wins.
        let mut d = skills("s", 3);
        d[0].key = "Bad".into();
        let err = SkillTree::flat(&title("Rust"), d).unwrap_err();
        assert_eq!(err.issue, IssueKind::TooShort);
        let mut b = branch("a", 2);
        b.key = "Bad".into();
        let err = SkillTree::tree(vec![b, branch("b", 3)]).unwrap_err();
        assert_eq!((err.field, err.issue), ("skills", IssueKind::TooShort));
    }
}
