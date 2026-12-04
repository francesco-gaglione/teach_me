//! The Socratic inputs a Generator or Recorder case may seed (issue #14):
//! `tutoring_mode`, `skills` and `surprise`, plus the Generator-only lesson
//! kind (issue #23): `lesson_kind`, `branch` and `weakest`. Production does not pass the mode
//! and the surprise check yet (issue #15), so the case carries them and the
//! runner hands them to the composition root's handlers (`AppState::*_with`). A
//! case with none of the fields keeps the plain handlers: the existing suites
//! run exactly as before.

use anyhow::{anyhow, bail};
use application::socratic_input::validator_context;
use application::{LessonKindInput, SocraticInput, SurpriseCheck};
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
    /// `lesson_kind` with its `branch` / `weakest`: a diagnostic or an assessment.
    pub kind: Option<LessonKindInput>,
}

/// The fields that only a Generator case may carry.
const KIND_FIELDS: [&str; 3] = ["lesson_kind", "branch", "weakest"];

/// A Recorder case takes none of the lesson-kind fields.
pub fn reject_kind_fields(case: &Case) -> anyhow::Result<()> {
    for field in KIND_FIELDS {
        if case.get(field).is_some_and(|v| !v.is_null()) {
            bail!("a Recorder case takes no `{field}`: only the Generator is given a lesson kind");
        }
    }
    Ok(())
}

fn key_of(raw: &str, field: &str) -> anyhow::Result<SkillKey> {
    SkillKey::parse(raw).map_err(|e| anyhow!("`{field}` {raw:?} is not a valid key: {e:?}"))
}

/// Reads `lesson_kind`, `branch` and `weakest` against the case's decomposition.
fn kind_of(
    case: &Case,
    tree: Option<&SkillTree>,
    mode: Option<TopicMode>,
) -> anyhow::Result<Option<LessonKindInput>> {
    let present = |f: &str| case.get(f).filter(|v| !v.is_null());
    let Some(kind) = present("lesson_kind") else {
        for field in ["branch", "weakest"] {
            if present(field).is_some() {
                bail!("`{field}` needs `lesson_kind`");
            }
        }
        return Ok(None);
    };
    let kind = match kind.as_str() {
        Some(k @ ("diagnostic" | "branch_assessment" | "final_assessment")) => k,
        other => bail!(
            "`lesson_kind` must be \"diagnostic\", \"branch_assessment\" or \"final_assessment\", found {other:?}"
        ),
    };
    let Some(tree) = tree else {
        bail!("`lesson_kind` needs `skills`: the kind is about its branches");
    };
    if mode != Some(TopicMode::Socratic) {
        bail!("`lesson_kind` needs `tutoring_mode`: \"socratic\"");
    }
    if present("surprise").is_some() {
        bail!("`surprise` and `lesson_kind` cannot go together: only a normal lesson has one");
    }
    let branches = tree.branches();
    if kind == "final_assessment" {
        if present("branch").is_some() {
            bail!("`branch` is not allowed with `lesson_kind` \"final_assessment\"");
        }
        let Some(w) = present("weakest") else {
            bail!("`lesson_kind` \"final_assessment\" needs `weakest`");
        };
        let Some(map) = w.as_object() else {
            bail!("`weakest` must be an object {{\"<branch>\": \"<skill>\"}}");
        };
        if let Some(unknown) = map
            .keys()
            .find(|k| branches.iter().all(|b| b.key.as_str() != *k))
        {
            bail!("`weakest` names {unknown:?}, which is not a branch of the case's skills");
        }
        let weakest = branches
            .iter()
            .map(|b| {
                let Some(skill) = map.get(b.key.as_str()) else {
                    bail!("`weakest` has no entry for the branch {:?}", b.key.as_str());
                };
                let skill = skill
                    .as_str()
                    .ok_or_else(|| anyhow!("`weakest.{}` must be a skill key", b.key.as_str()))?;
                if b.skills.iter().all(|s| s.key.as_str() != skill) {
                    bail!(
                        "`weakest.{}` {skill:?} is not a skill of that branch",
                        b.key.as_str()
                    );
                }
                Ok((b.key.clone(), key_of(skill, "weakest")?))
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        return Ok(Some(LessonKindInput::FinalAssessment { weakest }));
    }
    if present("weakest").is_some() {
        bail!("`weakest` is only for `lesson_kind` \"final_assessment\"");
    }
    let Some(name) = present("branch") else {
        bail!("`lesson_kind` \"{kind}\" needs `branch`");
    };
    let name = name
        .as_str()
        .ok_or_else(|| anyhow!("`branch` must be a branch key"))?;
    let Some(branch) = branches.iter().find(|b| b.key.as_str() == name) else {
        bail!("`branch` {name:?} is not a branch of the case's skills");
    };
    let branch = branch.key.clone();
    Ok(Some(if kind == "diagnostic" {
        LessonKindInput::Diagnostic { branch }
    } else {
        LessonKindInput::BranchAssessment { branch }
    }))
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
        let kind = kind_of(case, tree.as_ref(), mode)?;
        Ok(Self {
            mode,
            tree,
            surprise,
            kind,
        })
    }

    /// True when the case seeds any of the fields.
    #[must_use]
    pub fn is_set(&self) -> bool {
        self.mode.is_some() || self.tree.is_some() || self.surprise.is_some() || self.kind.is_some()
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

    /// What §11.4 needs for the document: the kind's context when the case
    /// has a `lesson_kind`, else the one of a `lesson`. `None` only when the
    /// case has neither skills nor the socratic mode, so such a case is
    /// validated as before; socratic mode without skills still gets a context
    /// (no branches), so the rules that need no skill, like the prediction
    /// one, are checked.
    #[must_use]
    pub fn validator_context(&self) -> Option<SocraticContext> {
        // The very context the in-job Validator builds for the kind.
        if let Some(kind) = &self.kind {
            return Some(validator_context(kind, self.branches()));
        }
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
    use domain::SocraticLessonKind;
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

    // ----- lesson kind (#23)

    fn kind_case(extra: serde_json::Value) -> serde_json::Value {
        let mut raw = json!({"tutoring_mode": "socratic", "skills": skills()});
        raw.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        raw
    }

    fn parse(raw: serde_json::Value) -> anyhow::Result<SocraticSeed> {
        SocraticSeed::from_case(&case(raw), "Rust")
    }

    fn key(s: &str) -> SkillKey {
        SkillKey::parse(s).unwrap()
    }

    #[test]
    fn a_diagnostic_and_a_branch_assessment_parse_with_their_branch() {
        let seed = parse(kind_case(
            json!({"lesson_kind": "diagnostic", "branch": "tr"}),
        ))
        .unwrap();
        assert!(seed.is_set());
        assert_eq!(
            seed.kind,
            Some(LessonKindInput::Diagnostic { branch: key("tr") })
        );
        let context = seed.validator_context().unwrap();
        assert_eq!(context.kind, SocraticLessonKind::Diagnostic(key("tr")));
        assert!(context.socratic);
        assert_eq!(context.branches.len(), 2);
        assert!(context.weakest_skills.is_empty());
        let seed = parse(kind_case(
            json!({"lesson_kind": "branch_assessment", "branch": "own"}),
        ))
        .unwrap();
        assert_eq!(
            seed.kind,
            Some(LessonKindInput::BranchAssessment { branch: key("own") })
        );
        let context = seed.validator_context().unwrap();
        assert_eq!(
            context.kind,
            SocraticLessonKind::BranchAssessment(key("own"))
        );
        assert!(context.socratic);
    }

    #[test]
    fn a_final_assessment_takes_one_weakest_skill_per_branch() {
        let raw = kind_case(
            json!({"lesson_kind": "final_assessment", "weakest": {"tr": "tr_b", "own": "own_c"}}),
        );
        let seed = parse(raw).unwrap();
        // In the order of the branches, whatever the order of the object.
        assert_eq!(
            seed.kind,
            Some(LessonKindInput::FinalAssessment {
                weakest: vec![(key("own"), key("own_c")), (key("tr"), key("tr_b"))]
            })
        );
        let context = seed.validator_context().unwrap();
        assert_eq!(context.kind, SocraticLessonKind::FinalAssessment);
        assert!(context.socratic);
        assert_eq!(context.weakest_skills.get(&key("own")), Some(&key("own_c")));
        assert_eq!(context.weakest_skills.get(&key("tr")), Some(&key("tr_b")));
    }

    #[test]
    fn a_flat_decomposition_has_the_main_branch() {
        let skill = |k: &str| json!({"key": k, "name": k, "description": "d"});
        let listed = ["a", "b", "c", "d", "e", "f"].map(skill);
        let flat = json!({"structure": "flat", "skills": listed});
        let raw = json!({"tutoring_mode": "socratic", "skills": flat, "lesson_kind": "diagnostic", "branch": "main"});
        assert_eq!(
            parse(raw).unwrap().kind,
            Some(LessonKindInput::Diagnostic {
                branch: key("main")
            })
        );
    }

    #[test]
    fn the_kind_errors_are_never_ignored() {
        let bad = |raw| parse(raw).unwrap_err().to_string();
        let diag = json!({"lesson_kind": "diagnostic", "branch": "own"});
        let fin =
            json!({"lesson_kind": "final_assessment", "weakest": {"own": "own_a", "tr": "tr_a"}});
        // The kind needs skills and the socratic mode.
        assert!(
            bad(json!({"tutoring_mode": "socratic", "lesson_kind": "diagnostic", "branch": "own"}))
                .contains("needs `skills`")
        );
        assert!(
            bad(json!({"skills": skills(), "lesson_kind": "diagnostic", "branch": "own"}))
                .contains("tutoring_mode")
        );
        let standard = json!({"tutoring_mode": "standard", "skills": skills(), "lesson_kind": "diagnostic", "branch": "own"});
        assert!(bad(standard).contains("tutoring_mode"));
        // Unknown kind, surprise, orphan fields.
        assert!(
            bad(kind_case(json!({"lesson_kind": "exam", "branch": "own"}))).contains("lesson_kind")
        );
        let surprise = json!({"surprise": {"skill": "own_a", "probe": "standard"}});
        let mut with_surprise = kind_case(diag.clone());
        with_surprise
            .as_object_mut()
            .unwrap()
            .extend(surprise.as_object().unwrap().clone());
        assert!(bad(with_surprise).contains("surprise"));
        assert!(bad(kind_case(json!({"branch": "own"}))).contains("needs `lesson_kind`"));
        assert!(
            bad(kind_case(json!({"weakest": {"own": "own_a"}}))).contains("needs `lesson_kind`")
        );
        // Branch rules.
        assert!(bad(kind_case(json!({"lesson_kind": "diagnostic"}))).contains("needs `branch`"));
        assert!(
            bad(kind_case(json!({"lesson_kind": "branch_assessment"}))).contains("needs `branch`")
        );
        assert!(
            bad(kind_case(
                json!({"lesson_kind": "diagnostic", "branch": "nope"})
            ))
            .contains("not a branch")
        );
        let mut both = kind_case(diag);
        both.as_object_mut()
            .unwrap()
            .insert("weakest".into(), json!({"own": "own_a", "tr": "tr_a"}));
        assert!(bad(both).contains("only for"));
        let mut with_branch = kind_case(fin);
        with_branch
            .as_object_mut()
            .unwrap()
            .insert("branch".into(), json!("own"));
        assert!(bad(with_branch).contains("not allowed"));
        // Weakest rules.
        let weakest = |w| {
            bad(kind_case(
                json!({"lesson_kind": "final_assessment", "weakest": w}),
            ))
        };
        assert!(
            bad(kind_case(json!({"lesson_kind": "final_assessment"}))).contains("needs `weakest`")
        );
        assert!(weakest(json!({"own": "own_a"})).contains("no entry for the branch"));
        assert!(
            weakest(json!({"own": "own_a", "tr": "tr_a", "x": "own_a"})).contains("not a branch")
        );
        assert!(
            weakest(json!({"own": "tr_a", "tr": "tr_a"})).contains("not a skill of that branch")
        );
        assert!(
            weakest(json!({"own": "nope", "tr": "tr_a"})).contains("not a skill of that branch")
        );
        assert!(weakest(json!({"own": 3, "tr": "tr_a"})).contains("skill key"));
        assert!(weakest(json!("own_a")).contains("object"));
    }

    #[test]
    fn a_recorder_case_takes_no_kind_field() {
        for raw in [
            json!({"lesson_kind": "diagnostic"}),
            json!({"branch": "own"}),
            json!({"weakest": {}}),
        ] {
            assert!(reject_kind_fields(&case(raw)).is_err());
        }
        assert!(
            reject_kind_fields(&case(json!({"skills": skills(), "lesson_kind": null}))).is_ok()
        );
    }

    #[test]
    fn a_case_with_the_old_fields_has_no_kind() {
        let seed = parse(json!({"tutoring_mode": "socratic", "skills": skills(),
            "surprise": {"skill": "tr_b", "probe": "edge_case"}}))
        .unwrap();
        assert!(seed.kind.is_none());
        assert_eq!(
            seed.validator_context().unwrap().kind,
            SocraticLessonKind::Lesson
        );
    }
}
