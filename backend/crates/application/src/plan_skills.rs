//! The skills the Planner is shown and the keys it may answer with
//! (`backend/prompts/README.md`, `{{skills_section}}`; `docs/contracts/skills.md`).

use std::collections::HashSet;

use domain::skill::FLAT_BRANCH_KEY;
use domain::{SkillBranch, SkillStatus, SkillStructure};

use crate::context::one_line;

/// What the section says when the topic has no decomposition. The labels of
/// this section stay in Italian whatever the content language, like the other
/// empty sections.
pub const NO_SKILLS: &str = "Nessuna.";

/// A single branch called `main` is how the backend stores a flat list.
#[must_use]
pub fn structure_of(branches: &[SkillBranch]) -> SkillStructure {
    // A branch left with retired skills only (a mission change dropped it) is
    // history: the structure is the one of the version in force.
    let live: Vec<&SkillBranch> = branches
        .iter()
        .filter(|b| b.skills.iter().any(|s| is_active(s.status)))
        .collect();
    match live.as_slice() {
        [only] if only.key.as_str() == FLAT_BRANCH_KEY => SkillStructure::Flat,
        [] => SkillStructure::Flat,
        _ => SkillStructure::Tree,
    }
}

fn is_active(status: SkillStatus) -> bool {
    status == SkillStatus::Active
}

/// Keys of the `active` skills, or `None` when there are none: a topic
/// without skills gets a plan without skill keys.
#[must_use]
pub fn active_skill_keys(branches: &[SkillBranch]) -> Option<HashSet<String>> {
    let keys: HashSet<String> = branches
        .iter()
        .flat_map(|b| &b.skills)
        .filter(|s| is_active(s.status))
        .map(|s| s.key.as_str().to_owned())
        .collect();
    (!keys.is_empty()).then_some(keys)
}

/// The `{{skills_section}}` of the Planner: the current decomposition, the
/// `active` skills only. `branches` come ordered by position.
#[must_use]
pub fn skills_section(branches: &[SkillBranch]) -> String {
    if active_skill_keys(branches).is_none() {
        return NO_SKILLS.to_owned();
    }
    let structure = structure_of(branches);
    let mut lines = vec![match structure {
        SkillStructure::Flat => "Struttura: piatta".to_owned(),
        SkillStructure::Tree => "Struttura: albero".to_owned(),
    }];
    for branch in branches {
        // A branch whose skills are all retired is left out: an empty
        // `Ramo` line would only invite the model to use the branch key.
        if !branch.skills.iter().any(|s| is_active(s.status)) {
            continue;
        }
        if structure == SkillStructure::Tree {
            lines.push(format!("Ramo [{}] {}", branch.key, one_line(&branch.name)));
        }
        lines.extend(
            branch
                .skills
                .iter()
                .filter(|s| is_active(s.status))
                .map(|s| {
                    format!(
                        "- [{}] {}: {}",
                        s.key,
                        one_line(&s.name),
                        one_line(&s.description)
                    )
                }),
        );
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::{BranchDraft, SkillDraft, SkillTree, TopicTitle};

    fn draft(key: &str, name: &str) -> SkillDraft {
        SkillDraft {
            key: key.into(),
            name: name.into(),
            description: "Prima riga\nseconda riga".into(),
        }
    }

    fn flat() -> Vec<SkillBranch> {
        let title = TopicTitle::parse("SOMMA.SE").unwrap();
        let drafts = ["a", "b", "c", "d"].map(|k| draft(k, &format!("Abilità {k}")));
        SkillTree::flat(&title, drafts.to_vec())
            .unwrap()
            .branches()
            .to_vec()
    }

    fn tree() -> Vec<SkillBranch> {
        let branch = |key: &str| BranchDraft {
            key: key.into(),
            name: format!("Area {key}"),
            skills: ["x", "y", "z"]
                .map(|s| draft(&format!("{key}_{s}"), &format!("Abilità {key}{s}")))
                .to_vec(),
        };
        SkillTree::tree(vec![branch("own"), branch("trait")])
            .unwrap()
            .branches()
            .to_vec()
    }

    #[test]
    fn no_decomposition_is_none() {
        assert_eq!(skills_section(&[]), "Nessuna.");
        assert_eq!(active_skill_keys(&[]), None);
    }

    #[test]
    fn a_flat_list_has_no_branch_line_and_one_line_per_skill() {
        let text = skills_section(&flat());
        assert_eq!(
            text,
            "Struttura: piatta\n- [a] Abilità a: Prima riga seconda riga\n- [b] Abilità b: Prima riga seconda riga\n- [c] Abilità c: Prima riga seconda riga\n- [d] Abilità d: Prima riga seconda riga"
        );
        assert!(!text.contains("Ramo"));
    }

    #[test]
    fn a_tree_lists_each_branch_then_its_skills() {
        let text = skills_section(&tree());
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "Struttura: albero");
        assert_eq!(lines[1], "Ramo [own] Area own");
        assert_eq!(lines[2], "- [own_x] Abilità ownx: Prima riga seconda riga");
        assert_eq!(lines[5], "Ramo [trait] Area trait");
        assert_eq!(lines.len(), 9);
    }

    #[test]
    fn retired_skills_are_not_shown_nor_accepted() {
        let mut branches = flat();
        branches[0].skills[1].status = SkillStatus::Retired;
        let text = skills_section(&branches);
        assert!(!text.contains("[b]"), "{text}");
        let keys = active_skill_keys(&branches).unwrap();
        assert!(!keys.contains("b") && keys.contains("a"));
    }

    #[test]
    fn a_branch_with_only_retired_skills_is_not_shown() {
        let mut branches = tree();
        for skill in &mut branches[1].skills {
            skill.status = SkillStatus::Retired;
        }
        let text = skills_section(&branches);
        assert!(!text.contains("Ramo [trait]"), "{text}");
        assert!(text.contains("Ramo [own]"), "{text}");
        assert_eq!(text.lines().count(), 5, "{text}");
    }

    #[test]
    fn branch_keys_are_not_skill_keys() {
        let keys = active_skill_keys(&tree()).unwrap();
        assert!(!keys.contains("own") && keys.contains("own_x"));
    }
}
