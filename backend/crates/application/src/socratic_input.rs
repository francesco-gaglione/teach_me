//! Socratic inputs of the Generator and the Recorder: the sections of their
//! context that name the Topic's skills, the tutoring mode and the surprise
//! check (`docs/contracts/skills.md` §7.7, `sdui.md` §11).
//!
//! The sections render the whole block, heading included, or the empty string
//! when they do not apply: the templates put the placeholder at the end of an
//! existing line, so a lesson without decomposition gets the context it always
//! had, byte for byte. The labels stay in Italian whatever the content
//! language, like the other sections.

use domain::{
    LessonKind, LessonSpec, Probe, SkillBranch, SkillKey, SkillStatus, SocraticBranch,
    SocraticContext, SocraticLessonKind, TopicMode, diagnostic_single_question_from,
};

use crate::context::one_line;

/// The surprise check of the lesson being written: the skill to evidence and
/// the proof to ask for. Picking it is not done here (it belongs to the flow
/// that calls the Generator).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurpriseCheck {
    pub skill_key: SkillKey,
    pub skill_name: String,
    pub probe: Probe,
}

/// What the Generator is told about tutoring besides the Topic's skills.
/// The default is "standard, no surprise check": production passes it until
/// the flow that decides them is wired. It is deliberately not read from the
/// Topic row, whose `tutoring_mode` defaults to `socratic`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocraticInput {
    pub mode: TopicMode,
    pub surprise: Option<SurpriseCheck>,
}

impl Default for SocraticInput {
    fn default() -> Self {
        Self {
            mode: TopicMode::Standard,
            surprise: None,
        }
    }
}

/// The wire name of a probe (`skills.md` §2).
#[must_use]
pub const fn probe_name(probe: Probe) -> &'static str {
    match probe {
        Probe::Standard => "standard",
        Probe::EdgeCase => "edge_case",
        Probe::TeachBack => "teach_back",
    }
}

/// Writes the backend's surprise-check choice over the generated
/// `surprise_check` open answer (`skills.md` §7.7). The model may omit the
/// probe or pick another; a missing one would be stored as `standard`, so a
/// requested `edge_case` or `teach_back` would never count as a level-5
/// proof. The backend's choice wins and generation does not fail. The skill
/// is rewritten too, for symmetry (the Validator already rejects a mismatch).
pub fn apply_surprise_choice(document: &mut serde_json::Value, choice: &SurpriseCheck) {
    let Some(blocks) = document
        .get_mut("blocks")
        .and_then(serde_json::Value::as_array_mut)
    else {
        return;
    };
    for block in blocks {
        let is_surprise = block.get("type").and_then(serde_json::Value::as_str)
            == Some("open_answer")
            && block.get("purpose").and_then(serde_json::Value::as_str) == Some("surprise_check");
        if is_surprise {
            block["skill"] = serde_json::Value::from(choice.skill_key.as_str());
            block["probe"] = serde_json::Value::from(probe_name(choice.probe));
        }
    }
}

/// `{{skills_section}}` of the Generator and the Recorder: the `active`
/// skills, one line each, or the empty string when the Topic has none.
/// `branches` come ordered by position.
#[must_use]
pub fn skills_block(branches: &[SkillBranch], lesson_branch: Option<&SkillKey>) -> String {
    let lines: Vec<String> = branches
        .iter()
        .flat_map(|b| b.skills.iter())
        .filter(|s| s.status == SkillStatus::Active)
        .map(|s| {
            format!(
                "- [{}] {} (branch: {})",
                s.key,
                one_line(&s.name),
                s.branch_key
            )
        })
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    let branch_line = crate::plan_skills::lesson_branch_line(branches, lesson_branch)
        .map_or_else(String::new, |l| format!("\n{l}"));
    format!(
        "\n\n## Skill attive dell'argomento\n{}{branch_line}",
        lines.join("\n")
    )
}

/// A non-empty section followed by the rules that go with it, as one block;
/// an empty section stays empty, so a lesson without them is unchanged.
#[must_use]
pub fn with_rules(section: String, rules: &str) -> String {
    if section.is_empty() || rules.trim().is_empty() {
        return section;
    }
    format!("{section}\n\n{}", rules.trim_end())
}

/// The kind of the lesson the Generator writes when it is not a normal one
/// (the Tech lead decision of issue #23). Keys only: names, descriptions and
/// the active skills are read from the Topic's tree at write time, and the
/// Generator is never told levels, goal, evidence or thresholds (it writes
/// questions, it does not decide levels).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LessonKindInput {
    Diagnostic {
        branch: SkillKey,
    },
    BranchAssessment {
        branch: SkillKey,
    },
    /// One `(branch, weakest skill)` per branch, chosen by the caller.
    FinalAssessment {
        weakest: Vec<(SkillKey, SkillKey)>,
    },
}

impl LessonKindInput {
    /// The kind the row of a lesson written for this input stores.
    #[must_use]
    pub const fn lesson_kind(&self) -> LessonKind {
        match self {
            Self::Diagnostic { .. } => LessonKind::Diagnostic,
            Self::BranchAssessment { .. } => LessonKind::BranchAssessment,
            Self::FinalAssessment { .. } => LessonKind::FinalAssessment,
        }
    }

    /// The branch of the row: the final assessment spans every branch.
    #[must_use]
    pub fn branch_key(&self) -> Option<&SkillKey> {
        match self {
            Self::Diagnostic { branch } | Self::BranchAssessment { branch } => Some(branch),
            Self::FinalAssessment { .. } => None,
        }
    }

    /// What a queued job asks for, against the Topic's tree as it is now:
    /// `None` for a normal lesson. A final assessment gets the weakest
    /// skill of each branch that has active skills (`skills.md` §7.8).
    #[must_use]
    pub fn from_spec(spec: &LessonSpec, branches: &[SkillBranch]) -> Option<Self> {
        let branch = || spec.branch_key().cloned();
        match spec.kind() {
            LessonKind::Lesson => None,
            LessonKind::Diagnostic => branch().map(|branch| Self::Diagnostic { branch }),
            LessonKind::BranchAssessment => {
                branch().map(|branch| Self::BranchAssessment { branch })
            }
            LessonKind::FinalAssessment => Some(Self::FinalAssessment {
                weakest: domain::weakest_per_branch(branches),
            }),
        }
    }
}

/// A key of the input that the Topic's tree does not have (as an active
/// skill): a bug of the caller, reported as an internal job error.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum LessonKindError {
    #[error("branch '{0}' is not in the topic's skill tree")]
    UnknownBranch(SkillKey),
    #[error("skill '{skill}' is not an active skill of branch '{branch}'")]
    UnknownSkill { branch: SkillKey, skill: SkillKey },
    /// A partial list would silently drop a branch from the assessment.
    #[error("branch '{0}' has active skills but no weakest skill")]
    MissingWeakest(SkillKey),
    #[error("branch '{0}' has more than one weakest skill")]
    DuplicateWeakest(SkillKey),
}

fn branch_of<'a>(
    branches: &'a [SkillBranch],
    key: &SkillKey,
) -> Result<&'a SkillBranch, LessonKindError> {
    branches
        .iter()
        .find(|b| &b.key == key)
        .ok_or_else(|| LessonKindError::UnknownBranch(key.clone()))
}

fn active_skills(branch: &SkillBranch) -> impl Iterator<Item = &domain::Skill> {
    branch
        .skills
        .iter()
        .filter(|s| s.status == SkillStatus::Active)
}

const KIND_HEADING: &str = "\n\n## Tipo di lezione\n";

/// `{{lesson_kind_section}}` of the Generator: the kind and the skills to
/// write on, or the empty string for a normal lesson (`None`). `branches`
/// come ordered by position.
///
/// # Errors
/// A branch or skill key the tree does not have.
pub fn lesson_kind_block(
    input: Option<&LessonKindInput>,
    branches: &[SkillBranch],
) -> Result<String, LessonKindError> {
    let Some(input) = input else {
        return Ok(String::new());
    };
    match input {
        LessonKindInput::Diagnostic { branch } => {
            let b = branch_of(branches, branch)?;
            let skills: Vec<&domain::Skill> = active_skills(b).collect();
            // The questions per skill are decided here, from the domain rule
            // the Validator checks, so the prompt never counts.
            let single_from = diagnostic_single_question_from(skills.len());
            let lines: Vec<String> = skills
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    format!(
                        "- [{}] {}: {} (domande: {})",
                        s.key,
                        one_line(&s.name),
                        one_line(&s.description),
                        if i >= single_from { 1 } else { 2 }
                    )
                })
                .collect();
            Ok(branch_kind("diagnostic", b, &lines))
        }
        LessonKindInput::BranchAssessment { branch } => {
            let b = branch_of(branches, branch)?;
            let lines: Vec<String> = active_skills(b)
                .map(|s| {
                    format!(
                        "- [{}] {}: {}",
                        s.key,
                        one_line(&s.name),
                        one_line(&s.description)
                    )
                })
                .collect();
            Ok(branch_kind("branch_assessment", b, &lines))
        }
        LessonKindInput::FinalAssessment { weakest } => {
            // Exactly one per branch that has active skills: the caller picks
            // them all, and a partial list must not go out silently.
            for (i, (branch, _)) in weakest.iter().enumerate() {
                if weakest[..i].iter().any(|(b, _)| b == branch) {
                    return Err(LessonKindError::DuplicateWeakest(branch.clone()));
                }
            }
            if let Some(b) = branches.iter().find(|b| {
                active_skills(b).next().is_some() && !weakest.iter().any(|(k, _)| k == &b.key)
            }) {
                return Err(LessonKindError::MissingWeakest(b.key.clone()));
            }
            let mut weak = Vec::with_capacity(weakest.len());
            for (branch, skill) in weakest {
                let b = branch_of(branches, branch)?;
                let s = active_skills(b).find(|s| &s.key == skill).ok_or_else(|| {
                    LessonKindError::UnknownSkill {
                        branch: branch.clone(),
                        skill: skill.clone(),
                    }
                })?;
                weak.push(format!(
                    "- Ramo [{}] {}: [{}] {}: {}",
                    b.key,
                    one_line(&b.name),
                    s.key,
                    one_line(&s.name),
                    one_line(&s.description)
                ));
            }
            Ok(format!(
                "{KIND_HEADING}Tipo: final_assessment\nSkill più debole per ramo:\n{}\nSkill attive per il problema integrato:\n{}",
                weak.join("\n"),
                skills_lines(branches).join("\n")
            ))
        }
    }
}

fn skills_lines(branches: &[SkillBranch]) -> Vec<String> {
    branches
        .iter()
        .flat_map(|b| b.skills.iter())
        .filter(|s| s.status == SkillStatus::Active)
        .map(|s| {
            format!(
                "- [{}] {} (branch: {})",
                s.key,
                one_line(&s.name),
                s.branch_key
            )
        })
        .collect()
}

fn branch_kind(kind: &str, b: &SkillBranch, lines: &[String]) -> String {
    format!(
        "{KIND_HEADING}Tipo: {kind}\nRamo: [{}] {}\nSkill del ramo, in ordine:\n{}",
        b.key,
        one_line(&b.name),
        lines.join("\n")
    )
}

fn socratic_tree(branches: &[SkillBranch]) -> Vec<SocraticBranch> {
    branches
        .iter()
        .map(|b| SocraticBranch {
            key: b.key.clone(),
            skills: active_skills(b).map(|s| s.key.clone()).collect(),
        })
        .collect()
}

/// What the Validator needs to check a normal lesson of a socratic topic
/// (§11.4): the tree's active skills and the surprise check the backend chose.
#[must_use]
pub fn lesson_validator_context(
    input: &SocraticInput,
    branches: &[SkillBranch],
) -> SocraticContext {
    let ctx = SocraticContext::new(
        socratic_tree(branches),
        SocraticLessonKind::Lesson,
        input.mode == TopicMode::Socratic,
    );
    match &input.surprise {
        Some(s) => ctx.with_surprise_check_skill(s.skill_key.clone()),
        None => ctx,
    }
}

/// What the Validator needs to check a document of this kind (§11.4): the
/// tree's active skills in position order, the kind, and the weakest skills.
/// The structure rules apply whatever the Topic's mode: a standard-mode
/// topic can have a final assessment too.
#[must_use]
pub fn validator_context(input: &LessonKindInput, branches: &[SkillBranch]) -> SocraticContext {
    let tree = socratic_tree(branches);
    match input {
        LessonKindInput::Diagnostic { branch } => {
            SocraticContext::new(tree, SocraticLessonKind::Diagnostic(branch.clone()), true)
        }
        LessonKindInput::BranchAssessment { branch } => SocraticContext::new(
            tree,
            SocraticLessonKind::BranchAssessment(branch.clone()),
            true,
        ),
        LessonKindInput::FinalAssessment { weakest } => weakest.iter().fold(
            SocraticContext::new(tree, SocraticLessonKind::FinalAssessment, true),
            |ctx, (b, s)| ctx.with_weakest_skill(b.clone(), s.clone()),
        ),
    }
}

/// `{{socratic_section}}` of the Generator: only in socratic mode.
#[must_use]
pub fn socratic_block(input: &SocraticInput) -> String {
    if input.mode != TopicMode::Socratic {
        return String::new();
    }
    let surprise = match &input.surprise {
        Some(s) => format!(
            "Controllo a sorpresa: skill [{}] {}, probe: {}",
            s.skill_key,
            one_line(&s.skill_name),
            probe_name(s.probe)
        ),
        None => "Controllo a sorpresa: nessuno.".to_owned(),
    };
    format!(
        "\n\n## Modalità di tutoraggio\nModalità: {}\n{surprise}",
        input.mode.as_str()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::{BranchDraft, SkillDraft, SkillTree};

    fn tree() -> Vec<SkillBranch> {
        let skill = |k: &str| SkillDraft {
            key: k.into(),
            name: format!("Abilità {k}"),
            description: "d".into(),
        };
        let branch = BranchDraft {
            key: "own".into(),
            name: "Ownership".into(),
            skills: ["own_a", "own_b", "own_c"].map(skill).to_vec(),
        };
        let other = BranchDraft {
            key: "tr".into(),
            name: "Traits".into(),
            skills: ["tr_a", "tr_b", "tr_c"].map(skill).to_vec(),
        };
        SkillTree::tree(vec![branch, other])
            .unwrap()
            .branches()
            .to_vec()
    }

    /// Every `{{name}}` of a template, in order.
    fn placeholders(template: &str) -> Vec<&str> {
        template
            .split("{{")
            .skip(1)
            .filter_map(|rest| rest.split("}}").next())
            .collect()
    }

    /// With no decomposition the new placeholders must leave the context
    /// exactly as it was before them: the template without the tokens,
    /// rendered with the other variables, is the reference.
    fn assert_context_unchanged(
        template: &str,
        new: &[&str],
        sections: &[(&str, String)],
        next_heading: &str,
    ) {
        use crate::prompts::render_template_in;
        let language = domain::ContentLanguage::default();
        let names: Vec<&str> = placeholders(template)
            .into_iter()
            .filter(|n| *n != "content_language" && !new.contains(n))
            .collect();
        let values: Vec<String> = names.iter().map(|n| format!("<{n}>")).collect();
        let mut vars: Vec<(&str, &str)> = names
            .iter()
            .zip(&values)
            .map(|(n, v)| (*n, v.as_str()))
            .collect();
        let old_template = new.iter().fold(template.to_owned(), |t, n| {
            t.replace(&format!("{{{{{n}}}}}"), "")
        });
        let before = render_template_in(&old_template, language, &vars).unwrap();
        vars.extend(sections.iter().map(|(n, v)| (*n, v.as_str())));
        let after = render_template_in(template, language, &vars).unwrap();
        assert_eq!(after, before);
        // The plan section runs straight into the next heading, as before.
        assert!(
            after.contains(&format!("<plan_section>\n\n{next_heading}")),
            "{after}"
        );
        for n in new {
            assert!(
                template.contains(&format!("{{{{{n}}}}}")),
                "{n} is not in the template"
            );
        }
    }

    #[test]
    fn the_generator_context_is_byte_identical_without_skills_and_by_default() {
        assert_context_unchanged(
            crate::LessonPrompts::embedded().generator.context_template,
            &["skills_section", "socratic_section", "lesson_kind_section"],
            &[
                ("skills_section", skills_block(&[], None)),
                (
                    "socratic_section",
                    socratic_block(&SocraticInput::default()),
                ),
                ("lesson_kind_section", lesson_kind_block(None, &[]).unwrap()),
            ],
            "## Che cosa la persona ha già dimostrato",
        );
    }

    #[test]
    fn the_recorder_context_is_byte_identical_without_skills() {
        assert_context_unchanged(
            crate::LessonPrompts::embedded().recorder.context_template,
            &["skills_section"],
            &[("skills_section", skills_block(&[], None))],
            "## Termini presentati dalla lezione",
        );
    }

    #[test]
    fn no_skills_and_default_input_render_nothing() {
        assert_eq!(skills_block(&[], None), "");
        assert_eq!(socratic_block(&SocraticInput::default()), "");
    }

    #[test]
    fn skills_are_one_line_each_with_their_branch() {
        let text = skills_block(&tree(), None);
        assert!(text.starts_with(
            "\n\n## Skill attive dell'argomento\n- [own_a] Abilità own_a (branch: own)\n"
        ));
        assert!(text.ends_with("- [tr_c] Abilità tr_c (branch: tr)"));
        assert_eq!(text.lines().filter(|l| l.starts_with("- [")).count(), 6);
    }

    #[test]
    fn the_lessons_branch_closes_the_skills_of_a_tree() {
        let key = SkillKey::parse("tr").unwrap();
        let text = skills_block(&tree(), Some(&key));
        assert!(
            text.ends_with("(branch: tr)\nRamo della lezione: [tr]"),
            "{text}"
        );
    }

    #[test]
    fn retired_skills_are_left_out() {
        let mut branches = tree();
        branches[0].skills[0].status = SkillStatus::Retired;
        assert!(!skills_block(&branches, None).contains("own_a"));
    }

    #[test]
    fn the_socratic_section_names_the_surprise_or_says_there_is_none() {
        let none = SocraticInput {
            mode: TopicMode::Socratic,
            surprise: None,
        };
        assert_eq!(
            socratic_block(&none),
            "\n\n## Modalità di tutoraggio\nModalità: socratic\nControllo a sorpresa: nessuno."
        );
        let some = SocraticInput {
            mode: TopicMode::Socratic,
            surprise: Some(SurpriseCheck {
                skill_key: SkillKey::parse("own_a").unwrap(),
                skill_name: "Abilità own_a".into(),
                probe: Probe::EdgeCase,
            }),
        };
        assert!(
            socratic_block(&some)
                .ends_with("Controllo a sorpresa: skill [own_a] Abilità own_a, probe: edge_case")
        );
        // Standard mode never shows it, even with a surprise at hand.
        let standard = SocraticInput {
            mode: TopicMode::Standard,
            ..some
        };
        assert_eq!(socratic_block(&standard), "");
    }

    // ----- lesson kind (#23)

    fn n_skills(n: usize) -> Vec<SkillBranch> {
        let draft = |i: usize| SkillDraft {
            key: format!("s{i}"),
            name: format!("Nome {i}"),
            description: "Sa\nfare.".into(),
        };
        // The tree's own limits (3 to 8 skills a branch) are not the point
        // here, so it is built with 3 and resized below.
        let skills = (0..3).map(draft).collect();
        let mut branches = SkillTree::tree(vec![
            BranchDraft {
                key: "own".into(),
                name: "Ownership".into(),
                skills,
            },
            BranchDraft {
                key: "tr".into(),
                name: "Traits".into(),
                skills: ["t0", "t1", "t2"]
                    .map(|k| SkillDraft {
                        key: k.into(),
                        name: format!("Tratto {k}"),
                        description: "d".into(),
                    })
                    .to_vec(),
            },
        ])
        .unwrap()
        .branches()
        .to_vec();
        let template = branches[0].skills[0].clone();
        branches[0].skills.truncate(n);
        for i in branches[0].skills.len()..n {
            branches[0].skills.push(domain::Skill {
                key: key(&format!("s{i}")),
                name: format!("Nome {i}"),
                description: "Sa\nfare.".into(),
                position: u32::try_from(i).unwrap(),
                ..template.clone()
            });
        }
        branches
    }

    fn key(s: &str) -> SkillKey {
        SkillKey::parse(s).unwrap()
    }

    fn diagnostic() -> LessonKindInput {
        LessonKindInput::Diagnostic { branch: key("own") }
    }

    #[test]
    fn no_kind_renders_nothing() {
        assert_eq!(lesson_kind_block(None, &n_skills(6)).unwrap(), "");
    }

    #[test]
    fn a_diagnostic_lists_the_branch_skills_with_their_question_count() {
        assert_eq!(
            lesson_kind_block(Some(&diagnostic()), &n_skills(3)).unwrap(),
            "\n\n## Tipo di lezione\nTipo: diagnostic\nRamo: [own] Ownership\nSkill del ramo, in ordine:\n- [s0] Nome 0: Sa fare. (domande: 2)\n- [s1] Nome 1: Sa fare. (domande: 2)\n- [s2] Nome 2: Sa fare. (domande: 2)"
        );
    }

    #[test]
    fn the_single_question_skills_are_the_last_by_position() {
        let singles = |n: usize| {
            lesson_kind_block(Some(&diagnostic()), &n_skills(n))
                .unwrap()
                .lines()
                .filter(|l| l.ends_with("(domande: 1)"))
                .map(|l| l.split(' ').nth(1).unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(singles(6).len(), 0);
        assert_eq!(singles(7), ["[s5]", "[s6]"]);
        assert_eq!(
            singles(10),
            [
                "[s2]", "[s3]", "[s4]", "[s5]", "[s6]", "[s7]", "[s8]", "[s9]"
            ]
        );
    }

    #[test]
    fn a_branch_assessment_has_no_question_count() {
        let kind = LessonKindInput::BranchAssessment { branch: key("tr") };
        assert_eq!(
            lesson_kind_block(Some(&kind), &n_skills(3)).unwrap(),
            "\n\n## Tipo di lezione\nTipo: branch_assessment\nRamo: [tr] Traits\nSkill del ramo, in ordine:\n- [t0] Tratto t0: d\n- [t1] Tratto t1: d\n- [t2] Tratto t2: d"
        );
    }

    #[test]
    fn a_final_assessment_names_the_weakest_per_branch_and_every_active_skill() {
        let kind = LessonKindInput::FinalAssessment {
            weakest: vec![(key("own"), key("s1")), (key("tr"), key("t2"))],
        };
        let mut branches = n_skills(2);
        branches[1].skills[0].status = SkillStatus::Retired;
        assert_eq!(
            lesson_kind_block(Some(&kind), &branches).unwrap(),
            "\n\n## Tipo di lezione\nTipo: final_assessment\nSkill più debole per ramo:\n- Ramo [own] Ownership: [s1] Nome 1: Sa fare.\n- Ramo [tr] Traits: [t2] Tratto t2: d\nSkill attive per il problema integrato:\n- [s0] Nome 0 (branch: own)\n- [s1] Nome 1 (branch: own)\n- [t1] Tratto t1 (branch: tr)\n- [t2] Tratto t2 (branch: tr)"
        );
    }

    #[test]
    fn a_job_spec_becomes_the_kind_input_against_the_current_tree() {
        use domain::LessonSpec;
        let mut branches = n_skills(2);
        // Lowest level wins, the first by position on a tie; a branch with no
        // active skill has none.
        branches[0].skills[1].level = domain::SkillLevel::new(3).unwrap();
        for skill in &mut branches[1].skills {
            skill.status = SkillStatus::Retired;
        }
        let final_spec = LessonSpec::new(LessonKind::FinalAssessment, None).unwrap();
        assert_eq!(
            LessonKindInput::from_spec(&final_spec, &branches),
            Some(LessonKindInput::FinalAssessment {
                weakest: vec![(key("own"), key("s0"))]
            })
        );
        let diagnostic = LessonSpec::new(LessonKind::Diagnostic, Some(key("own"))).unwrap();
        assert_eq!(
            LessonKindInput::from_spec(&diagnostic, &branches),
            Some(LessonKindInput::Diagnostic { branch: key("own") })
        );
        let lesson = LessonSpec::lesson(Some(key("own")));
        assert_eq!(LessonKindInput::from_spec(&lesson, &branches), None);
    }

    #[test]
    fn retired_skills_are_left_out_of_a_branch_kind() {
        let mut branches = n_skills(3);
        branches[0].skills[0].status = SkillStatus::Retired;
        let text = lesson_kind_block(Some(&diagnostic()), &branches).unwrap();
        assert!(!text.contains("[s0]"), "{text}");
        assert!(text.contains("[s1]"), "{text}");
    }

    #[test]
    fn a_key_the_tree_lacks_is_an_error() {
        let nope = LessonKindInput::Diagnostic {
            branch: key("nope"),
        };
        assert_eq!(
            lesson_kind_block(Some(&nope), &n_skills(3)),
            Err(LessonKindError::UnknownBranch(key("nope")))
        );
        let retired = LessonKindInput::FinalAssessment {
            weakest: vec![(key("own"), key("s0")), (key("tr"), key("t0"))],
        };
        let mut branches = n_skills(3);
        branches[0].skills[0].status = SkillStatus::Retired;
        assert!(matches!(
            lesson_kind_block(Some(&retired), &branches),
            Err(LessonKindError::UnknownSkill { .. })
        ));
    }

    #[test]
    fn a_final_assessment_needs_exactly_one_weakest_skill_per_branch() {
        let missing = LessonKindInput::FinalAssessment {
            weakest: vec![(key("own"), key("s0"))],
        };
        assert_eq!(
            lesson_kind_block(Some(&missing), &n_skills(3)),
            Err(LessonKindError::MissingWeakest(key("tr")))
        );
        let twice = LessonKindInput::FinalAssessment {
            weakest: vec![
                (key("own"), key("s0")),
                (key("tr"), key("t0")),
                (key("own"), key("s1")),
            ],
        };
        assert_eq!(
            lesson_kind_block(Some(&twice), &n_skills(3)),
            Err(LessonKindError::DuplicateWeakest(key("own")))
        );
        // A branch with no active skill needs none.
        let mut branches = n_skills(3);
        for s in &mut branches[1].skills {
            s.status = SkillStatus::Retired;
        }
        let only_own = LessonKindInput::FinalAssessment {
            weakest: vec![(key("own"), key("s0"))],
        };
        assert!(lesson_kind_block(Some(&only_own), &branches).is_ok());
    }

    #[test]
    fn blank_rules_leave_the_section_unchanged() {
        assert_eq!(with_rules("\n\nX".to_owned(), ""), "\n\nX");
        assert_eq!(with_rules("\n\nX".to_owned(), "  \n\n"), "\n\nX");
        assert_eq!(with_rules("\n\nX".to_owned(), "R\n"), "\n\nX\n\nR");
        assert_eq!(with_rules(String::new(), "R"), "");
    }

    #[test]
    fn the_validator_context_follows_the_kind() {
        let mut branches = n_skills(3);
        branches[0].skills[0].status = SkillStatus::Retired;
        let kind = LessonKindInput::FinalAssessment {
            weakest: vec![(key("own"), key("s1"))],
        };
        let ctx = validator_context(&kind, &branches);
        assert_eq!(ctx.kind, SocraticLessonKind::FinalAssessment);
        assert!(ctx.socratic);
        assert_eq!(ctx.branches[0].skills, [key("s1"), key("s2")]);
        assert_eq!(ctx.weakest_skills.get(&key("own")), Some(&key("s1")));
        assert_eq!(
            validator_context(&diagnostic(), &branches).kind,
            SocraticLessonKind::Diagnostic(key("own"))
        );
    }
}
