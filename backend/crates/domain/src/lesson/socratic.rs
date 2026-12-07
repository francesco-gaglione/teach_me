//! Socratic rules of the Validator (contract §11.4).
//!
//! The schema cannot express these rules, so they live here. All of them
//! need a [`SocraticContext`]; without one the Validator behaves as it did
//! before (including `difficulty` on a non-diagnostic question, which the
//! parser accepts and the context-free Validator does not check).

use std::collections::{HashMap, HashSet};

use super::model::{
    Block, BlockKind, LessonDocument, LessonErrorCode as Code, LessonIssue, OpenAnswerDifficulty,
    OpenAnswerPurpose,
};
use crate::skill::SkillKey;

/// Normalises a model-written document so no question can announce itself as
/// optional: the surprise check must stay a surprise (the app shows a
/// "optional" chip when `required` is false), and the questions of a
/// diagnostic or an assessment are the whole lesson. `required` defaults to
/// true (`sdui.md` §4), so a lesson that never writes it is left untouched
/// byte for byte; only an explicit `false` is rewritten. Silent on purpose: a
/// repair round would cost a model call for a field the backend can settle.
pub fn force_required_questions(document: &mut serde_json::Value, kind: crate::LessonKind) {
    let all = kind != crate::LessonKind::Lesson;
    let Some(blocks) = document
        .get_mut("blocks")
        .and_then(serde_json::Value::as_array_mut)
    else {
        return;
    };
    for block in blocks {
        let is_target = block.get("type").and_then(serde_json::Value::as_str)
            == Some("open_answer")
            && (all
                || block.get("purpose").and_then(serde_json::Value::as_str)
                    == Some("surprise_check"));
        if is_target && block.get("required") == Some(&serde_json::Value::Bool(false)) {
            block["required"] = serde_json::Value::Bool(true);
        }
    }
}

/// Placement lessons ask at most this many questions per branch
/// (`skills.md` §7.4).
const MAX_DIAGNOSTIC_QUESTIONS: usize = 12;

/// Position from which the skills of a diagnostic get a single question
/// (`skills.md` §7.4): with more than 6 skills the last `2n - 12` by position
/// get only the medium one, all of them from 12 skills up (the count
/// saturates). Equal to `n_skills` when no skill is affected. The Validator
/// and the Generator's input both read it, so the prompt never counts.
#[must_use]
pub fn diagnostic_single_question_from(n_skills: usize) -> usize {
    if n_skills > 6 {
        n_skills.saturating_sub((2 * n_skills).saturating_sub(MAX_DIAGNOSTIC_QUESTIONS))
    } else {
        n_skills
    }
}

/// `kind` of the lesson (`lessons.md` §2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocraticLessonKind {
    Lesson,
    /// Placement lesson of the branch with this key (`branch_key`).
    Diagnostic(SkillKey),
    /// Assessment of the branch with this key (`branch_key`).
    BranchAssessment(SkillKey),
    FinalAssessment,
}

/// A branch of the Topic's decomposition. A flat Topic has the single
/// implicit branch `main`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocraticBranch {
    pub key: SkillKey,
    /// Skill keys in `position` order: the diagnosis rule depends on it.
    pub skills: Vec<SkillKey>,
}

/// What §11.4 needs besides the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocraticContext {
    /// The Topic's decomposition. Empty means the Topic has none (`skills_state`
    /// = `none`): then no `skill` is required.
    pub branches: Vec<SocraticBranch>,
    pub kind: SocraticLessonKind,
    /// `tutoring_mode = socratic`: the per-kind structure rules apply only
    /// then, while the skill rules apply in both modes.
    pub socratic: bool,
    /// Skill chosen by the backend for the surprise check (`skills.md` §7.7);
    /// `None` when there is no surprise check.
    pub surprise_check_skill: Option<SkillKey>,
    /// `final_assessment` only: the weakest skill of a branch, chosen by the
    /// backend (`skills.md` §7.8), keyed by branch. When a branch has one, its
    /// assessment must be on that skill; otherwise any skill of the branch
    /// will do.
    pub weakest_skills: HashMap<SkillKey, SkillKey>,
}

impl SocraticContext {
    #[must_use]
    pub fn new(branches: Vec<SocraticBranch>, kind: SocraticLessonKind, socratic: bool) -> Self {
        Self {
            branches,
            kind,
            socratic,
            weakest_skills: HashMap::new(),
            surprise_check_skill: None,
        }
    }

    #[must_use]
    pub fn with_surprise_check_skill(mut self, key: SkillKey) -> Self {
        self.surprise_check_skill = Some(key);
        self
    }

    #[must_use]
    pub fn with_weakest_skill(mut self, branch: SkillKey, skill: SkillKey) -> Self {
        self.weakest_skills.insert(branch, skill);
        self
    }

    /// The branch of a `diagnostic` or `branch_assessment` lesson, if the
    /// context knows it.
    fn lesson_branch(&self) -> Option<&SocraticBranch> {
        match &self.kind {
            SocraticLessonKind::Diagnostic(key) | SocraticLessonKind::BranchAssessment(key) => {
                self.branches.iter().find(|b| &b.key == key)
            }
            _ => None,
        }
    }
}

fn issue(path: String, code: Code, message: String) -> LessonIssue {
    LessonIssue {
        path,
        code,
        message,
    }
}

fn is_exercise(b: &Block) -> bool {
    matches!(
        b.kind,
        BlockKind::QuizSingle { .. }
            | BlockKind::QuizMulti { .. }
            | BlockKind::FillBlank { .. }
            | BlockKind::OrderSteps { .. }
            | BlockKind::Flashcard { .. }
            | BlockKind::OpenAnswer { .. }
    )
}

/// `(purpose, difficulty)` of an `open_answer`.
fn open_answer(b: &Block) -> Option<(OpenAnswerPurpose, Option<OpenAnswerDifficulty>)> {
    match &b.kind {
        BlockKind::OpenAnswer {
            purpose,
            difficulty,
            ..
        } => Some((*purpose, *difficulty)),
        _ => None,
    }
}

fn purpose_of(b: &Block) -> Option<OpenAnswerPurpose> {
    open_answer(b).map(|(p, _)| p)
}

/// Presence rules between `purpose` and `difficulty`, `rubric`,
/// `rubric_points` (§11.4). They depend only on the document, so they run
/// without a Socratic context too (after the schema early return, like every
/// other rule). Shape errors of the fields are `schema` issues of the parser.
pub fn purpose_fields(all: &[&Block], out: &mut Vec<LessonIssue>) {
    for b in all {
        let BlockKind::OpenAnswer {
            purpose,
            difficulty,
            has_rubric,
            has_rubric_points,
            ..
        } = &b.kind
        else {
            continue;
        };
        let mut push = |field: &str, message: String| {
            out.push(issue(
                format!("{}/{field}", b.path),
                Code::OpenAnswerPurposeFields,
                message,
            ));
        };
        let id = &b.id;
        let diagnostic = *purpose == OpenAnswerPurpose::Diagnostic;
        if diagnostic && difficulty.is_none() {
            push(
                "difficulty",
                format!(
                    "L'open_answer '{id}' ha purpose 'diagnostic': serve 'difficulty' (easy, medium o hard)."
                ),
            );
        } else if !diagnostic && difficulty.is_some() {
            push(
                "difficulty",
                format!("L'open_answer '{id}' non ha purpose 'diagnostic': rimuovi 'difficulty'."),
            );
        }
        if *purpose == OpenAnswerPurpose::Integrated {
            if *has_rubric {
                push(
                    "rubric",
                    format!(
                        "L'open_answer '{id}' ha purpose 'integrated': rimuovi 'rubric' e usa 'rubric_points'."
                    ),
                );
            }
            if !has_rubric_points {
                push(
                    "rubric_points",
                    format!(
                        "L'open_answer '{id}' ha purpose 'integrated': serve 'rubric_points' (da 2 a 6 punti)."
                    ),
                );
            }
        } else {
            if !has_rubric {
                push(
                    "rubric",
                    format!(
                        "L'open_answer '{id}' ha bisogno di 'rubric' (solo purpose 'integrated' usa 'rubric_points')."
                    ),
                );
            }
            if *has_rubric_points {
                push(
                    "rubric_points",
                    format!(
                        "L'open_answer '{id}' non ha purpose 'integrated': rimuovi 'rubric_points'."
                    ),
                );
            }
        }
    }
}

/// Skill rules, then the per-kind structure rules.
pub fn check(
    ctx: &SocraticContext,
    doc: &LessonDocument,
    all: &[&Block],
    out: &mut Vec<LessonIssue>,
) {
    let branch_kind = matches!(
        ctx.kind,
        SocraticLessonKind::Diagnostic(_) | SocraticLessonKind::BranchAssessment(_)
    );
    if branch_kind && ctx.lesson_branch().is_none() {
        // The branch is part of the kind: a key the Topic does not have is a
        // wrong context, not something to skip silently.
        out.push(structure(
            "/blocks",
            "Il ramo indicato per la lezione non è tra i rami dell'argomento (ramo sconosciuto): non posso controllare la struttura.".to_owned(),
        ));
    }
    skill_rules(ctx, all, out);
    if holds_only_questions(ctx) {
        // Whatever the tutoring mode (§11.4).
        only_questions(doc, out);
    }
    if ctx.socratic {
        match &ctx.kind {
            SocraticLessonKind::Lesson => lesson(ctx, doc, all, out),
            SocraticLessonKind::Diagnostic(_) => diagnostic(ctx, all, out),
            SocraticLessonKind::BranchAssessment(_) => branch_assessment(ctx, all, out),
            SocraticLessonKind::FinalAssessment => final_assessment(ctx, doc, all, out),
        }
    }
}

/// `diagnostic`, `branch_assessment` and `final_assessment` lessons hold only
/// a title and `open_answer` blocks, and are exempt from the
/// `primary_source` and `ask_agent` rules (§11.4).
#[must_use]
pub fn holds_only_questions(ctx: &SocraticContext) -> bool {
    ctx.kind != SocraticLessonKind::Lesson
}

const fn type_name(kind: &BlockKind) -> &'static str {
    match kind {
        BlockKind::Heading { .. } => "heading",
        BlockKind::Paragraph => "paragraph",
        BlockKind::Callout => "callout",
        BlockKind::Code => "code",
        BlockKind::GlossaryTerm { .. } => "glossary_term",
        BlockKind::QuizSingle { .. } => "quiz_single",
        BlockKind::QuizMulti { .. } => "quiz_multi",
        BlockKind::FillBlank { .. } => "fill_blank",
        BlockKind::OrderSteps { .. } => "order_steps",
        BlockKind::Flashcard { .. } => "flashcard",
        BlockKind::OpenAnswer { .. } => "open_answer",
        BlockKind::Checklist => "checklist",
        BlockKind::Prediction => "prediction",
        BlockKind::PrimarySource { .. } => "primary_source",
        BlockKind::LessonLink { .. } => "lesson_link",
        BlockKind::AskAgent => "ask_agent",
        BlockKind::MissingComponent { .. } => "missing_component",
        BlockKind::Diagram { .. } => "diagram",
        BlockKind::Unknown | BlockKind::Malformed => "sconosciuto",
    }
}

/// Only the title and `open_answer` blocks are allowed (§11.4). The title is
/// the first block: its level is `first_block_not_title`'s business. Unknown
/// and malformed blocks are already reported by their own codes.
fn only_questions(doc: &LessonDocument, out: &mut Vec<LessonIssue>) {
    for (i, b) in doc.blocks.iter().enumerate() {
        let allowed = match &b.kind {
            BlockKind::OpenAnswer { .. } | BlockKind::Unknown | BlockKind::Malformed => true,
            BlockKind::Heading { .. } => i == 0,
            _ => false,
        };
        if !allowed {
            out.push(structure(
                b.path.clone(),
                format!(
                    "Il blocco '{}' ({}) non è ammesso: questa lezione ha solo il titolo (heading di livello 1) e blocchi open_answer. Metti il contesto nel testo della domanda.",
                    b.id,
                    type_name(&b.kind)
                ),
            ));
        }
    }
}

fn skill_rules(ctx: &SocraticContext, all: &[&Block], out: &mut Vec<LessonIssue>) {
    if ctx.branches.is_empty() {
        return;
    }
    // Diagnosis and branch assessment may only use the skills of their
    // branch; if the branch is unknown to the context the Topic's skills are
    // the narrowest set that can still be checked.
    let allowed: HashSet<&SkillKey> = match ctx.lesson_branch() {
        Some(branch) => branch.skills.iter().collect(),
        None => ctx.branches.iter().flat_map(|b| &b.skills).collect(),
    };
    let scope = if ctx.lesson_branch().is_some() {
        "del ramo di questa lezione"
    } else {
        "di questo argomento"
    };
    for b in all.iter().filter(|b| is_exercise(b)) {
        #[allow(clippy::single_match_else)] // two symmetric arms read better than if-let
        match &b.skill {
            Some(skill) => {
                if !allowed.contains(skill) {
                    out.push(issue(
                        format!("{}/skill", b.path),
                        Code::UnknownSkill,
                        format!(
                            "L'esercizio '{}' usa la skill '{skill}', che non è un'abilità {scope}.",
                            b.id
                        ),
                    ));
                }
            }
            None => {
                // The integrated problem of the final assessment has no skill
                // by design (§11.4).
                let integrated_final = ctx.kind == SocraticLessonKind::FinalAssessment
                    && purpose_of(b) == Some(OpenAnswerPurpose::Integrated);
                if !integrated_final {
                    out.push(issue(
                        format!("{}/skill", b.path),
                        Code::SkillMissing,
                        format!(
                            "L'esercizio '{}' non ha 'skill': l'argomento ha una scomposizione, indica la chiave dell'abilità che verifica.",
                            b.id
                        ),
                    ));
                }
            }
        }
    }
}

fn structure(path: impl Into<String>, message: String) -> LessonIssue {
    issue(path.into(), Code::SocraticStructure, message)
}

fn lesson(ctx: &SocraticContext, doc: &LessonDocument, all: &[&Block], out: &mut Vec<LessonIssue>) {
    let predictions: Vec<&&Block> = all
        .iter()
        .filter(|b| matches!(b.kind, BlockKind::Prediction))
        .collect();
    if predictions.len() == 1 {
        // Expected: first block after the optional opening heading. The first
        // block is a level-1 heading in every valid lesson; if it is not,
        // `first_block_not_title` reports it and the prediction may be first.
        let first = usize::from(matches!(
            doc.blocks.first().map(|b| &b.kind),
            Some(BlockKind::Heading { .. })
        ));
        let at = doc
            .blocks
            .iter()
            .position(|b| matches!(b.kind, BlockKind::Prediction));
        if at != Some(first) {
            out.push(structure(
                predictions[0].path.clone(),
                format!(
                    "Il blocco prediction '{}' deve essere il primo dopo l'heading iniziale.",
                    predictions[0].id
                ),
            ));
        }
    } else {
        out.push(structure(
            "/blocks",
            format!(
                "Una lezione socratica ha esattamente un blocco prediction, subito dopo l'heading iniziale (trovati {}).",
                predictions.len()
            ),
        ));
    }

    let surprises: Vec<&&Block> = all
        .iter()
        .filter(|b| purpose_of(b) == Some(OpenAnswerPurpose::SurpriseCheck))
        .collect();
    for extra in surprises.iter().skip(1) {
        out.push(structure(
            extra.path.clone(),
            format!(
                "L'open_answer '{}' è un secondo surprise_check: ne è ammesso al massimo uno.",
                extra.id
            ),
        ));
    }
    if let Some(first) = surprises.first() {
        // No chosen skill means the backend decided there is no surprise check.
        if first.skill.is_none() || first.skill != ctx.surprise_check_skill {
            let wanted = ctx.surprise_check_skill.as_ref().map_or_else(
                || "nessuna (niente surprise_check)".to_owned(),
                ToString::to_string,
            );
            out.push(structure(
                format!("{}/skill", first.path),
                format!(
                    "Il surprise_check '{}' deve riguardare la skill scelta dal backend: {wanted}.",
                    first.id
                ),
            ));
        }
    }
}

fn diagnostic(ctx: &SocraticContext, all: &[&Block], out: &mut Vec<LessonIssue>) {
    // "Only open_answer with purpose = diagnostic" is read on the exercises
    // (and the prediction): the heading, primary_source and ask_agent that the
    // generic rules of §6 demand stay allowed.
    for b in all {
        // Other block types are reported by `only_questions`.
        let wrong = open_answer(b).is_some_and(|(p, _)| p != OpenAnswerPurpose::Diagnostic);
        if wrong {
            out.push(structure(
                b.path.clone(),
                format!(
                    "Nella diagnosi il blocco '{}' non è ammesso: solo open_answer con purpose 'diagnostic'.",
                    b.id
                ),
            ));
        }
    }
    // An unknown branch is reported by `check`.
    let Some(branch) = ctx.lesson_branch() else {
        return;
    };
    let n = branch.skills.len();
    // §7.4: with more than 6 skills, the last 2n - 12 get only the medium one.
    // Skills are in position order, so the highest positions come last. With
    // more than 12 skills the count saturates: every skill is medium only.
    let medium_only_from = diagnostic_single_question_from(n);
    let mut seen: HashMap<(&SkillKey, OpenAnswerDifficulty), usize> = HashMap::new();
    for b in all {
        let (Some((OpenAnswerPurpose::Diagnostic, Some(diff))), Some(skill)) =
            (open_answer(b), b.skill.as_ref())
        else {
            continue;
        };
        let Some(i) = branch.skills.iter().position(|s| s == skill) else {
            continue; // unknown_skill already reports it
        };
        let expected = diff == OpenAnswerDifficulty::Medium
            || (diff == OpenAnswerDifficulty::Hard && i < medium_only_from);
        let count = seen.entry((skill, diff)).or_default();
        *count += 1;
        if !expected || *count > 1 {
            let why = if expected {
                "è ripetuta"
            } else {
                "non è prevista per questa skill (una domanda medium e una hard per skill; solo medium per le ultime se il ramo ne ha più di 6)"
            };
            out.push(structure(
                format!("{}/difficulty", b.path),
                format!(
                    "Nella diagnosi la domanda '{}' ({skill}, {}) {why}.",
                    b.id,
                    diff_name(diff)
                ),
            ));
        }
    }
    let mut missing = Vec::new();
    for (i, skill) in branch.skills.iter().enumerate() {
        let wanted: &[OpenAnswerDifficulty] = if i < medium_only_from {
            &[OpenAnswerDifficulty::Medium, OpenAnswerDifficulty::Hard]
        } else {
            &[OpenAnswerDifficulty::Medium]
        };
        for d in wanted {
            if !seen.contains_key(&(skill, *d)) {
                missing.push(format!("{skill} ({})", diff_name(*d)));
            }
        }
    }
    if !missing.is_empty() {
        out.push(structure(
            "/blocks",
            format!(
                "Nella diagnosi mancano domande per: {}.",
                missing.join(", ")
            ),
        ));
    }
}

const fn diff_name(d: OpenAnswerDifficulty) -> &'static str {
    match d {
        OpenAnswerDifficulty::Easy => "easy",
        OpenAnswerDifficulty::Medium => "medium",
        OpenAnswerDifficulty::Hard => "hard",
    }
}

fn assessments<'a>(all: &[&'a Block]) -> Vec<&'a Block> {
    all.iter()
        .copied()
        .filter(|b| purpose_of(b) == Some(OpenAnswerPurpose::Assessment))
        .collect()
}

// "One assessment for each skill" does not forbid other exercises in the
// lesson (narrow reading of §11.4): only coverage and repeats are checked.
fn branch_assessment(ctx: &SocraticContext, all: &[&Block], out: &mut Vec<LessonIssue>) {
    // An unknown branch is reported by `check`.
    let Some(branch) = ctx.lesson_branch() else {
        return;
    };
    let found = assessments(all);
    let mut covered: HashSet<&SkillKey> = HashSet::new();
    for b in &found {
        if let Some(skill) = &b.skill
            && !covered.insert(skill)
        {
            out.push(structure(
                format!("{}/skill", b.path),
                format!(
                    "La skill '{skill}' ha già una domanda di verifica: una sola open_answer assessment per skill (blocco '{}').",
                    b.id
                ),
            ));
        }
    }
    let missing: Vec<String> = branch
        .skills
        .iter()
        .filter(|s| !covered.contains(s))
        .map(ToString::to_string)
        .collect();
    if !missing.is_empty() {
        out.push(structure(
            "/blocks",
            format!(
                "Nella verifica del ramo manca una open_answer con purpose 'assessment' per: {}.",
                missing.join(", ")
            ),
        ));
    }
}

fn final_assessment(
    ctx: &SocraticContext,
    doc: &LessonDocument,
    all: &[&Block],
    out: &mut Vec<LessonIssue>,
) {
    // As for the branch assessment, other exercises are allowed (narrow
    // reading). The weakest skill is checked only for the branches that the
    // context gives one for; otherwise any skill of the branch will do.
    let mut covered: HashSet<&SkillKey> = HashSet::new();
    for b in assessments(all) {
        let Some(skill) = &b.skill else { continue };
        let Some(branch) = ctx.branches.iter().find(|br| br.skills.contains(skill)) else {
            continue; // unknown_skill already reports it
        };
        if let Some(weakest) = ctx.weakest_skills.get(&branch.key)
            && weakest != skill
        {
            out.push(structure(
                format!("{}/skill", b.path),
                format!(
                    "La verifica del ramo '{}' deve riguardare la sua skill più debole, '{weakest}' (blocco '{}').",
                    branch.key, b.id
                ),
            ));
        }
        if !covered.insert(&branch.key) {
            out.push(structure(
                format!("{}/skill", b.path),
                format!(
                    "Il ramo '{}' ha già una domanda di verifica: una sola open_answer assessment per ramo (blocco '{}').",
                    branch.key, b.id
                ),
            ));
        }
    }
    let missing: Vec<String> = ctx
        .branches
        .iter()
        .filter(|b| !covered.contains(&b.key))
        .map(|b| b.key.to_string())
        .collect();
    if !missing.is_empty() {
        out.push(structure(
            "/blocks",
            format!(
                "Nella verifica finale manca una open_answer con purpose 'assessment' per i rami: {}.",
                missing.join(", ")
            ),
        ));
    }
    let integrated: Vec<&&Block> = all
        .iter()
        .filter(|b| purpose_of(b) == Some(OpenAnswerPurpose::Integrated))
        .collect();
    if integrated.len() != 1 {
        out.push(structure(
            "/blocks",
            format!(
                "La verifica finale ha esattamente una open_answer con purpose 'integrated' (trovate {}).",
                integrated.len()
            ),
        ));
    }
    if let [only] = integrated.as_slice()
        && doc
            .blocks
            .iter()
            .rfind(|b| !matches!(b.kind, BlockKind::Unknown | BlockKind::Malformed))
            .is_some_and(|last| last.path != only.path)
    {
        out.push(structure(
            only.path.clone(),
            format!(
                "Il problema integrato '{}' deve essere l'ultimo blocco della verifica finale.",
                only.id
            ),
        ));
    }
    for b in integrated {
        if b.skill.is_some() {
            out.push(structure(
                format!("{}/skill", b.path),
                format!(
                    "Il problema integrato '{}' non ha 'skill': rimuovila.",
                    b.id
                ),
            ));
        }
    }
}
