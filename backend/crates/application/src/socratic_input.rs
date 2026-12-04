//! Socratic inputs of the Generator and the Recorder: the sections of their
//! context that name the Topic's skills, the tutoring mode and the surprise
//! check (`docs/contracts/skills.md` §7.7, `sdui.md` §11).
//!
//! The sections render the whole block, heading included, or the empty string
//! when they do not apply: the templates put the placeholder at the end of an
//! existing line, so a lesson without decomposition gets the context it always
//! had, byte for byte. The labels stay in Italian whatever the content
//! language, like the other sections.

use domain::{Probe, SkillBranch, SkillKey, SkillStatus, TopicMode};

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

/// `{{skills_section}}` of the Generator and the Recorder: the `active`
/// skills, one line each, or the empty string when the Topic has none.
/// `branches` come ordered by position.
#[must_use]
pub fn skills_block(branches: &[SkillBranch]) -> String {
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
    format!("\n\n## Skill attive dell'argomento\n{}", lines.join("\n"))
}

/// A non-empty section followed by the rules that go with it, as one block;
/// an empty section stays empty, so a lesson without them is unchanged.
#[must_use]
pub fn with_rules(section: String, rules: &str) -> String {
    if section.is_empty() {
        return section;
    }
    format!("{section}\n\n{}", rules.trim_end())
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
            &["skills_section", "socratic_section"],
            &[
                ("skills_section", skills_block(&[])),
                (
                    "socratic_section",
                    socratic_block(&SocraticInput::default()),
                ),
            ],
            "## Che cosa la persona ha già dimostrato",
        );
    }

    #[test]
    fn the_recorder_context_is_byte_identical_without_skills() {
        assert_context_unchanged(
            crate::LessonPrompts::embedded().recorder.context_template,
            &["skills_section"],
            &[("skills_section", skills_block(&[]))],
            "## Termini presentati dalla lezione",
        );
    }

    #[test]
    fn no_skills_and_default_input_render_nothing() {
        assert_eq!(skills_block(&[]), "");
        assert_eq!(socratic_block(&SocraticInput::default()), "");
    }

    #[test]
    fn skills_are_one_line_each_with_their_branch() {
        let text = skills_block(&tree());
        assert!(text.starts_with(
            "\n\n## Skill attive dell'argomento\n- [own_a] Abilità own_a (branch: own)\n"
        ));
        assert!(text.ends_with("- [tr_c] Abilità tr_c (branch: tr)"));
        assert_eq!(text.lines().filter(|l| l.starts_with("- [")).count(), 6);
    }

    #[test]
    fn retired_skills_are_left_out() {
        let mut branches = tree();
        branches[0].skills[0].status = SkillStatus::Retired;
        assert!(!skills_block(&branches).contains("own_a"));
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
}
