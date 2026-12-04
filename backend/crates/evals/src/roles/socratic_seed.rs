//! The Socratic inputs a Generator or Recorder case may seed (issue #14):
//! `tutoring_mode`, `skills` and `surprise`. Production does not pass the mode
//! and the surprise check yet (issue #15), so the case carries them and the
//! runner hands them to the composition root's handlers (`AppState::*_with`). A
//! case with none of the fields keeps the plain handlers: the existing suites
//! run exactly as before.

use anyhow::{anyhow, bail};
use application::{SocraticInput, SurpriseCheck};
use domain::{
    Probe, SkillBranch, SkillKey, SkillRepository, SkillTree, SocraticBranch, SocraticContext,
    SocraticLessonKind, TopicMode, TopicTitle, UserId,
};
use infrastructure::SqliteSkillRepository;

use super::skills::tree_of;
use crate::seed::App;
use crate::suite::Case;

/// What a case says about the Topic's skills and tutoring.
#[derive(Debug, Default)]
pub struct SocraticSeed {
    /// `tutoring_mode`: `standard` | `socratic`; absent leaves the input at its default (standard).
    pub mode: Option<TopicMode>,
    /// `skills`: the decomposition, in the format of the Planner suites.
    pub tree: Option<SkillTree>,
    /// `surprise`: `{"skill": key, "probe": ...}`, the skill being one of `skills`.
    pub surprise: Option<SurpriseCheck>,
}

fn probe_of(name: &str) -> anyhow::Result<Probe> {
    match name {
        "standard" => Ok(Probe::Standard),
        "edge_case" => Ok(Probe::EdgeCase),
        "teach_back" => Ok(Probe::TeachBack),
        other => bail!(
            "`surprise.probe` must be \"standard\", \"edge_case\" or \"teach_back\", found {other:?}"
        ),
    }
}

impl SocraticSeed {
    /// Reads the three optional fields; a wrong value is an error of the case,
    /// never silently ignored.
    pub fn from_case(case: &Case, title: &str) -> anyhow::Result<Self> {
        let mode = match case.get("tutoring_mode").filter(|v| !v.is_null()) {
            None => None,
            Some(v) => Some(match v.as_str() {
                Some("standard") => TopicMode::Standard,
                Some("socratic") => TopicMode::Socratic,
                other => {
                    bail!("`tutoring_mode` must be \"standard\" or \"socratic\", found {other:?}")
                }
            }),
        };
        let topic_title = TopicTitle::parse(title)
            .map_err(|e| anyhow!("the case's topic title is not valid: {e:?}"))?;
        let tree = tree_of(case, "skills", &topic_title)?;
        let surprise = match case.get("surprise").filter(|v| !v.is_null()) {
            None => None,
            Some(s) => {
                let Some(tree) = &tree else {
                    bail!("`surprise` needs `skills`: it names one of them");
                };
                let key = super::str_of(s, "skill");
                let skill = tree
                    .branches()
                    .iter()
                    .flat_map(|b| &b.skills)
                    .find(|k| k.key.as_str() == key)
                    .ok_or_else(|| {
                        anyhow!("`surprise.skill` {key:?} is not one of the case's skills")
                    })?;
                Some(SurpriseCheck {
                    skill_key: SkillKey::parse(key)
                        .map_err(|e| anyhow!("`surprise.skill` is not a valid key: {e:?}"))?,
                    skill_name: skill.name.clone(),
                    probe: probe_of(super::str_of(s, "probe"))?,
                })
            }
        };
        Ok(Self {
            mode,
            tree,
            surprise,
        })
    }

    /// True when the case seeds any of the fields.
    #[must_use]
    pub fn is_set(&self) -> bool {
        self.mode.is_some() || self.tree.is_some() || self.surprise.is_some()
    }

    #[must_use]
    pub fn branches(&self) -> &[SkillBranch] {
        self.tree.as_ref().map_or(&[], SkillTree::branches)
    }

    /// What the Generator is told: standard with no surprise unless the case says.
    #[must_use]
    pub fn input(&self) -> SocraticInput {
        SocraticInput {
            mode: self.mode.unwrap_or(TopicMode::Standard),
            surprise: self.surprise.clone(),
        }
    }

    /// The decomposition and the mode as the real flow would have saved them.
    pub async fn seed(&self, app: &App) -> anyhow::Result<()> {
        if let Some(tree) = &self.tree {
            SqliteSkillRepository::new(app.pool.clone())
                .replace_tree(UserId::OWNER, app.topic, tree.branches())
                .await
                .map_err(|e| anyhow!("seed the case's skills: {e:?}"))?;
        }
        if let Some(mode) = self.mode {
            sqlx::query("UPDATE topics SET tutoring_mode = ? WHERE id = ?")
                .bind(mode.as_str())
                .bind(app.topic.to_string())
                .execute(&app.pool)
                .await?;
        }
        Ok(())
    }

    /// What §11.4 needs for a `lesson`-kind document. `None` only when the
    /// case has neither skills nor the socratic mode, so such a case is
    /// validated as before; socratic mode without skills still gets a context
    /// (no branches), so the rules that need no skill, like the prediction
    /// one, are checked.
    #[must_use]
    pub fn validator_context(&self) -> Option<SocraticContext> {
        let socratic = self.mode == Some(TopicMode::Socratic);
        if self.tree.is_none() && !socratic {
            return None;
        }
        let branches = self
            .branches()
            .iter()
            .map(|b| SocraticBranch {
                key: b.key.clone(),
                skills: b.skills.iter().map(|s| s.key.clone()).collect(),
            })
            .collect();
        let context = SocraticContext::new(branches, SocraticLessonKind::Lesson, socratic);
        Some(match &self.surprise {
            Some(s) => context.with_surprise_check_skill(s.skill_key.clone()),
            None => context,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn case(raw: serde_json::Value) -> Case {
        Case {
            id: "c".into(),
            raw,
        }
    }

    fn skills() -> serde_json::Value {
        json!({"structure": "tree", "branches": [
            {"key": "own", "name": "Ownership", "skills": [
                {"key": "own_a", "name": "A", "description": "d"}, {"key": "own_b", "name": "B", "description": "d"}, {"key": "own_c", "name": "C", "description": "d"}]},
            {"key": "tr", "name": "Traits", "skills": [
                {"key": "tr_a", "name": "D", "description": "d"}, {"key": "tr_b", "name": "E", "description": "d"}, {"key": "tr_c", "name": "F", "description": "d"}]}]})
    }

    #[test]
    fn a_case_without_the_fields_seeds_nothing() {
        let seed = SocraticSeed::from_case(&case(json!({"mission": {}})), "Rust").unwrap();
        assert!(!seed.is_set());
        assert!(seed.validator_context().is_none());
        assert_eq!(seed.input(), SocraticInput::default());
    }

    #[test]
    fn socratic_mode_without_skills_still_gets_a_validator_context() {
        let seed =
            SocraticSeed::from_case(&case(json!({"tutoring_mode": "socratic"})), "Rust").unwrap();
        let context = seed.validator_context().unwrap();
        assert!(context.socratic && context.branches.is_empty());
        let standard =
            SocraticSeed::from_case(&case(json!({"tutoring_mode": "standard"})), "Rust").unwrap();
        assert!(standard.validator_context().is_none());
    }

    #[test]
    fn the_fields_become_the_input_and_the_validator_context() {
        let raw = json!({"tutoring_mode": "socratic", "skills": skills(),
            "surprise": {"skill": "tr_b", "probe": "edge_case"}});
        let seed = SocraticSeed::from_case(&case(raw), "Rust").unwrap();
        assert!(seed.is_set());
        let input = seed.input();
        assert_eq!(input.mode, TopicMode::Socratic);
        let surprise = input.surprise.unwrap();
        assert_eq!(
            (
                surprise.skill_key.as_str(),
                surprise.skill_name.as_str(),
                surprise.probe
            ),
            ("tr_b", "E", Probe::EdgeCase)
        );
        let context = seed.validator_context().unwrap();
        assert!(context.socratic);
        assert_eq!(context.kind, SocraticLessonKind::Lesson);
        assert_eq!(context.branches.len(), 2);
        assert_eq!(context.surprise_check_skill.unwrap().as_str(), "tr_b");
    }

    #[test]
    fn skills_without_a_mode_apply_the_skill_rules_only() {
        let seed = SocraticSeed::from_case(&case(json!({"skills": skills()})), "Rust").unwrap();
        assert!(!seed.validator_context().unwrap().socratic);
        assert_eq!(seed.input().mode, TopicMode::Standard);
    }

    #[test]
    fn wrong_values_are_errors_of_the_case() {
        let bad = |raw| {
            SocraticSeed::from_case(&case(raw), "Rust")
                .unwrap_err()
                .to_string()
        };
        assert!(bad(json!({"tutoring_mode": "strict"})).contains("tutoring_mode"));
        assert!(bad(json!({"surprise": {"skill": "x", "probe": "standard"}})).contains("needs"));
        assert!(
            bad(json!({"skills": skills(), "surprise": {"skill": "nope", "probe": "standard"}}))
                .contains("not one of")
        );
        assert!(
            bad(json!({"skills": skills(), "surprise": {"skill": "own_a", "probe": "hard"}}))
                .contains("probe")
        );
    }
}
