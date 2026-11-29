//! A new version of the decomposition after a confirmed mission change
//! (`docs/contracts/skills.md` §3): which keys the model must not reuse, what
//! it is shown, and how its answer is merged with what is stored. Pure
//! functions; the job and the repository do the rest.

use std::collections::HashSet;

use domain::{Skill, SkillBranch, SkillKey, SkillStatus, SkillTree};

/// The map the model is shown: only what is active. A branch left with
/// retired skills only is history, not part of the current version.
pub(crate) fn active_tree(stored: &[SkillBranch]) -> Vec<SkillBranch> {
    stored
        .iter()
        .filter_map(|b| {
            let skills: Vec<Skill> = b
                .skills
                .iter()
                .filter(|s| s.status == SkillStatus::Active)
                .cloned()
                .collect();
            (!skills.is_empty()).then(|| SkillBranch {
                skills,
                ..b.clone()
            })
        })
        .collect()
}

/// Keys the model cannot see and must not reuse: retired skills and the
/// branches that no longer hold an active skill. Reusing one would clash with
/// the stored row (one key space per topic).
pub(crate) fn retired_keys(stored: &[SkillBranch]) -> Vec<SkillKey> {
    let mut keys = Vec::new();
    for branch in stored {
        if !branch
            .skills
            .iter()
            .any(|s| s.status == SkillStatus::Active)
        {
            keys.push(branch.key.clone());
        }
        keys.extend(
            branch
                .skills
                .iter()
                .filter(|s| s.status == SkillStatus::Retired)
                .map(|s| s.key.clone()),
        );
    }
    keys
}

/// What to save for the new version: the new tree, where a kept key carries
/// the stored skill (level and the rest) with the new name, description,
/// branch and position; every stored skill the tree dropped, retired, in its
/// branch (kept as a row even when the tree dropped the branch). Branches that
/// exist keep their status.
pub(crate) fn merge(stored: &[SkillBranch], tree: &SkillTree) -> Vec<SkillBranch> {
    let find_old = |key: &SkillKey| {
        stored
            .iter()
            .flat_map(|b| &b.skills)
            .find(|s| s.key == *key)
    };
    let mut out: Vec<SkillBranch> = tree
        .branches()
        .iter()
        .map(|new| SkillBranch {
            status: stored
                .iter()
                .find(|b| b.key == new.key)
                .map_or(new.status, |b| b.status),
            skills: new
                .skills
                .iter()
                .map(|s| {
                    find_old(&s.key).map_or_else(
                        || s.clone(),
                        |old| Skill {
                            branch_key: new.key.clone(),
                            name: s.name.clone(),
                            description: s.description.clone(),
                            position: s.position,
                            status: SkillStatus::Active,
                            ..old.clone()
                        },
                    )
                })
                .collect(),
            ..new.clone()
        })
        .collect();
    let kept: HashSet<&SkillKey> = tree
        .branches()
        .iter()
        .flat_map(|b| &b.skills)
        .map(|s| &s.key)
        .collect();
    for old_branch in stored {
        let dropped: Vec<&Skill> = old_branch
            .skills
            .iter()
            .filter(|s| !kept.contains(&s.key))
            .collect();
        if dropped.is_empty() {
            continue;
        }
        let at = if let Some(i) = out.iter().position(|b| b.key == old_branch.key) {
            i
        } else {
            let position = u32::try_from(out.len()).unwrap_or(u32::MAX);
            out.push(SkillBranch {
                position,
                skills: Vec::new(),
                ..old_branch.clone()
            });
            out.len() - 1
        };
        let branch = &mut out[at];
        for old in dropped {
            // After the active ones, in the order they had.
            let position = u32::try_from(branch.skills.len()).unwrap_or(u32::MAX);
            branch.skills.push(Skill {
                status: SkillStatus::Retired,
                position,
                ..old.clone()
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use domain::{BranchDraft, SkillDraft, SkillLevel, TopicTitle};

    use super::*;

    fn draft(key: &str) -> SkillDraft {
        SkillDraft {
            key: key.into(),
            name: format!("New {key}"),
            description: "New description".into(),
        }
    }

    fn flat(keys: &[&str]) -> SkillTree {
        SkillTree::flat(
            &TopicTitle::parse("Rust").unwrap(),
            keys.iter().map(|k| draft(k)).collect(),
        )
        .unwrap()
    }

    fn level(n: u8) -> SkillLevel {
        SkillLevel::new(n).unwrap()
    }

    /// The stored version 1: skills a-d, with levels 1..4.
    fn stored() -> Vec<SkillBranch> {
        let mut branches = flat(&["a", "b", "c", "d"]).branches().to_vec();
        for (i, s) in branches[0].skills.iter_mut().enumerate() {
            s.level = level(u8::try_from(i).unwrap() + 1);
            s.peak_level = s.level;
        }
        branches
    }

    #[test]
    fn a_kept_skill_keeps_its_level_and_takes_the_new_text() {
        let merged = merge(&stored(), &flat(&["b", "c", "d", "e"]));
        let b = merged[0]
            .skills
            .iter()
            .find(|s| s.key.as_str() == "b")
            .unwrap();
        assert_eq!(b.level, level(2));
        assert_eq!(b.name, "New b");
        assert_eq!(b.status, SkillStatus::Active);
    }

    #[test]
    fn a_dropped_skill_is_retired_with_its_level_after_the_active_ones() {
        let merged = merge(&stored(), &flat(&["b", "c", "d", "e"]));
        let skills = &merged[0].skills;
        assert_eq!(skills.len(), 5);
        let a = skills.last().unwrap();
        assert_eq!((a.key.as_str(), a.status), ("a", SkillStatus::Retired));
        assert_eq!((a.level, a.position), (level(1), 4));
        let e = skills.iter().find(|s| s.key.as_str() == "e").unwrap();
        assert_eq!(e.level, level(0));
        assert_eq!(e.status, SkillStatus::Active);
    }

    #[test]
    fn earlier_retired_skills_are_carried_over_and_their_keys_listed() {
        let mut first = stored();
        first[0].skills[0].status = SkillStatus::Retired;
        let merged = merge(&first, &flat(&["b", "c", "d", "e"]));
        assert!(
            merged[0]
                .skills
                .iter()
                .any(|s| s.key.as_str() == "a" && s.status == SkillStatus::Retired)
        );
        let keys = retired_keys(&first);
        assert_eq!(keys, vec![SkillKey::parse("a").unwrap()]);
        assert_eq!(active_tree(&first)[0].skills.len(), 3);
    }

    #[test]
    fn a_dropped_branch_stays_with_its_retired_skills_and_is_not_active() {
        let branch = |key: &str, skills: &[&str]| BranchDraft {
            key: key.into(),
            name: format!("Branch {key}"),
            skills: skills.iter().map(|k| draft(k)).collect(),
        };
        let old = SkillTree::tree(vec![
            branch("x", &["a", "b", "c"]),
            branch("y", &["d", "e", "f"]),
        ])
        .unwrap();
        let new = SkillTree::tree(vec![
            branch("x", &["a", "b", "c"]),
            branch("z", &["g", "h", "i"]),
        ])
        .unwrap();
        let merged = merge(old.branches(), &new);
        assert_eq!(merged.len(), 3);
        let y = merged.iter().find(|b| b.key.as_str() == "y").unwrap();
        assert_eq!(y.position, 2);
        assert!(y.skills.iter().all(|s| s.status == SkillStatus::Retired));

        // Stored as such, the branch is history: not shown, its key is taken.
        assert_eq!(active_tree(&merged).len(), 2);
        assert_eq!(retired_keys(&merged).len(), 4);
    }
}
