//! Skill decomposition: splits a Topic into skills with one structured LLM
//! call and at most one repair (ticket 31, `docs/contracts/skills.md` §2-5).
//! The prompt, its placeholders and the seven checks applied here are
//! specified in `backend/prompts/README.md`, section "Skills". No job, no
//! persistence: the caller (the eval runner, later the job) owns both.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use domain::llm::{LlmMessage, LlmProvider, LlmRequest, LlmRole, MessageRole, SystemBlock};
use domain::skill::{
    BRANCH_SKILLS, BranchDraft, FLAT_BRANCH_KEY, FLAT_SKILLS, SKILL_DESCRIPTION_MAX_CHARS,
    SKILL_NAME_MAX_CHARS, SkillBranch, SkillDraft, SkillKey, SkillStatus, SkillStructure,
    SkillTree, TREE_BRANCHES,
};
use domain::{
    ContentLanguage, JobErrorCode, LearningRecord, Lesson, MissionContent, RecordStatus, Resource,
    ResourceKind, TopicTitle,
};
use serde_json::{Value, json};

use crate::context::{STARTING_POINT_UNDECLARED, bullet_list, one_line};
use crate::lesson_context::{MAX_LESSONS_SHOWN, MAX_PLANNER_SOURCES, cut};
use crate::prompts::{RolePrompts, TemplateError, render_template_in};
use crate::structured::{
    self, OutputSchema, RepairSpec, Spent, bullet_problems, check_schema, final_text, parse_object,
};

/// Active records shown to the model in the existing-Topic variant. More than
/// the Planner's 60 because every record must be assigned to a skill; the ones
/// above the cap are left out and reported in [`Decomposition::unassigned_records`].
pub const MAX_RECORDS_ASSIGNED: usize = 200;
const RECORD_BODY_SHOWN: usize = 400;
/// Violations listed in one repair request.
const MAX_REPORTED: usize = 30;
const KICKOFF: &str = "Procedi.";
const NOT_PROVIDED: &str = "Not provided.";
/// Words a skill name must not start with (rule 4): "understanding X" cannot be
/// checked by one question. One list for every content language, shared with
/// the eval checks.
pub const VAGUE_NAME_VERBS: [&str; 9] = [
    "understand",
    "understanding",
    "know",
    "knowing",
    "learn",
    "learning",
    "capire",
    "conoscere",
    "imparare",
];

/// What the decomposition reads. The variants are chosen by the optional
/// fields: neither = new Topic, `existing` = records to assign, `current` = a
/// mission change. `existing` and `current` together are refused.
#[derive(Debug, Clone, Copy)]
pub struct DecompositionInput<'a> {
    pub topic_title: &'a TopicTitle,
    pub language: ContentLanguage,
    pub mission: &'a MissionContent,
    pub resources: &'a [Resource],
    pub existing: Option<ExistingTopic<'a>>,
    pub current: Option<CurrentSkills<'a>>,
    /// Keys of skills already retired in the Topic: a new key must not reuse
    /// them (the model does not see them).
    pub retired_keys: &'a [SkillKey],
}

/// A Topic that already has lessons and records (`skill_backfill`).
#[derive(Debug, Clone, Copy)]
pub struct ExistingTopic<'a> {
    pub lessons: &'a [Lesson],
    /// Any order; only the `active` ones are used.
    pub records: &'a [LearningRecord],
}

/// The latest version's skills, shown when a mission change is decomposed.
#[derive(Debug, Clone, Copy)]
pub struct CurrentSkills<'a> {
    pub structure: SkillStructure,
    pub branches: &'a [SkillBranch],
}

/// One record placed on one skill. `record_number` is the number the model
/// saw; mapping it back to the record is the caller's job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordAssignment {
    pub record_number: u32,
    pub skill_key: SkillKey,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decomposition {
    /// Flat lists come under the branch `main`, named after the Topic.
    pub tree: SkillTree,
    /// One per record shown; empty outside the existing-Topic variant.
    pub record_assignments: Vec<RecordAssignment>,
    /// Active records over the cap, left out of the call and not assigned.
    pub unassigned_records: usize,
    /// Rule-4 violations (a name starting with a vague verb) the repair did
    /// not remove: accepted, but worth a look.
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DecompositionError {
    #[error("records and current skills cannot be decomposed together")]
    ConflictingVariants,
    #[error("the prompt or its schema cannot be used: {0}")]
    Prompt(String),
    #[error("the model call failed: {0:?}")]
    Upstream(JobErrorCode),
    /// Still invalid after the one repair; the violations are the last ones.
    #[error("the decomposition is invalid after one repair ({} violations)", .0.len())]
    InvalidOutput(Vec<String>),
}

impl DecompositionError {
    /// The code a job would fail with.
    #[must_use]
    pub const fn job_code(&self) -> JobErrorCode {
        match self {
            Self::ConflictingVariants | Self::Prompt(_) => JobErrorCode::Internal,
            Self::Upstream(code) => *code,
            Self::InvalidOutput(_) => JobErrorCode::InvalidOutput,
        }
    }
}

impl From<TemplateError> for DecompositionError {
    fn from(e: TemplateError) -> Self {
        Self::Prompt(e.to_string())
    }
}

pub struct SkillDecomposer {
    llm: Arc<dyn LlmProvider>,
    prompts: RolePrompts,
}

impl SkillDecomposer {
    #[must_use]
    pub fn new(llm: Arc<dyn LlmProvider>, prompts: RolePrompts) -> Self {
        Self { llm, prompts }
    }

    /// One call plus, if the output breaks a rule, one repair. `spent` sums
    /// the calls made, also when this fails.
    #[allow(clippy::too_many_lines)] // one pass: render, call, check, repair
    pub async fn decompose(
        &self,
        input: &DecompositionInput<'_>,
        spent: &mut Spent,
    ) -> Result<Decomposition, DecompositionError> {
        if input.existing.is_some() && input.current.is_some() {
            return Err(DecompositionError::ConflictingVariants);
        }
        let role = &self.prompts;
        let schema = role
            .output_schema
            .ok_or_else(|| DecompositionError::Prompt("no output schema".into()))
            .and_then(|raw| {
                OutputSchema::parse(raw, "skill_decomposition")
                    .map_err(|e| DecompositionError::Prompt(e.to_string()))
            })?;
        let shown = ShownRecords::of(input.existing.as_ref());
        let context = render_template_in(
            role.context_template,
            input.language,
            &[
                ("topic_title", &one_line(input.topic_title.as_str())),
                ("mission_why", &one_line(input.mission.why())),
                (
                    "mission_success",
                    &bullet_list(input.mission.success_criteria()),
                ),
                (
                    "mission_starting_point",
                    &input
                        .mission
                        .starting_point()
                        .map_or_else(|| STARTING_POINT_UNDECLARED.to_owned(), one_line),
                ),
                (
                    "mission_constraints",
                    &bullet_list(input.mission.constraints()),
                ),
                (
                    "mission_out_of_scope",
                    &bullet_list(input.mission.out_of_scope()),
                ),
                ("resources_section", &resources_section(input.resources)),
                ("lessons_section", &lessons_section(input.existing.as_ref())),
                (
                    "records_section",
                    &records_section(input.existing.as_ref(), &shown),
                ),
                (
                    "current_skills_section",
                    &current_skills_section(input.current.as_ref()),
                ),
            ],
        )?;
        let system = vec![
            SystemBlock {
                text: role.system.to_owned(),
                cache_breakpoint: true,
            },
            SystemBlock {
                text: context,
                cache_breakpoint: false,
            },
        ];

        let facts = Facts::of(input, &shown);
        let check =
            |text: &str, lenient: bool| facts.check(text, &schema, input.topic_title, lenient);

        let mut request = LlmRequest::new(LlmRole::Skills, "skills.decompose");
        request.system.clone_from(&system);
        request.messages = vec![LlmMessage::text(MessageRole::User, KICKOFF)];
        request.output = schema.format();
        let response = structured::call_complete(self.llm.as_ref(), role.version, &request, spent)
            .await
            .map_err(DecompositionError::Upstream)?;
        let text = final_text(&response.message);
        let problems = match check(&text, false) {
            Ok(parsed) => return Ok(facts.finish(parsed)),
            Err(problems) => problems,
        };
        tracing::warn!(
            problems = problems.len(),
            "skill decomposition rejected, repairing"
        );
        let message = render_template_in(
            role.repair_template,
            input.language,
            &[
                ("errors", &bullet_problems(&problems)),
                ("previous_output", &text),
            ],
        )?;
        let spec = RepairSpec {
            role: LlmRole::Skills,
            trace_label: "skills.repair",
            system,
            schema: &schema,
            prompt_version: role.version,
            max_output_tokens: None,
            strict: true,
        };
        let fixed = structured::repair_once(self.llm.as_ref(), &spec, message, spent)
            .await
            .map_err(DecompositionError::Upstream)?;
        // After the repair a vague first verb is only a warning.
        match check(&fixed, true) {
            Ok(parsed) => Ok(facts.finish(parsed)),
            Err(problems) => {
                tracing::warn!(problems = problems.len(), "the skill repair did not help");
                Err(DecompositionError::InvalidOutput(problems))
            }
        }
    }
}

// ---------- context sections ----------

fn lines_or(none: &str, header: Option<String>, lines: Vec<String>) -> String {
    if lines.is_empty() {
        return none.to_owned();
    }
    header
        .into_iter()
        .chain(lines)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Knowledge sources with an https URL, in saved order, at most 12. No ids and
/// no URLs: the step does not cite them.
fn resources_section(resources: &[Resource]) -> String {
    let lines = resources
        .iter()
        .filter(|r| {
            r.kind == ResourceKind::Knowledge
                && r.url.as_deref().is_some_and(|u| u.starts_with("https://"))
        })
        .take(MAX_PLANNER_SOURCES)
        .map(|r| {
            format!(
                "- {} — {} Use for: {}",
                one_line(&r.title),
                one_line(&r.annotation),
                one_line(&r.use_for)
            )
        })
        .collect();
    lines_or("None.", None, lines)
}

fn lessons_section(existing: Option<&ExistingTopic<'_>>) -> String {
    let Some(existing) = existing else {
        return NOT_PROVIDED.to_owned();
    };
    let mut sorted: Vec<&Lesson> = existing.lessons.iter().collect();
    sorted.sort_by_key(|l| l.number);
    let total = sorted.len();
    let shown = &sorted[total.saturating_sub(MAX_LESSONS_SHOWN)..];
    let header = (total > MAX_LESSONS_SHOWN)
        .then(|| format!("(showing the {MAX_LESSONS_SHOWN} most recent of {total})"));
    let lines = shown
        .iter()
        .map(|l| {
            format!(
                "- lesson {} · {} · \"{}\": {}",
                l.number,
                l.status.as_str(),
                one_line(&l.title),
                one_line(&l.objective)
            )
        })
        .collect();
    lines_or("None.", header, lines)
}

/// The active records the model sees, `number` ascending, and how many were
/// left out by the cap (the lowest numbers go first).
struct ShownRecords<'a> {
    shown: Vec<&'a LearningRecord>,
    left_out: usize,
}

impl<'a> ShownRecords<'a> {
    fn of(existing: Option<&ExistingTopic<'a>>) -> Self {
        let mut active: Vec<&LearningRecord> = existing
            .map_or_default(|e| e.records)
            .iter()
            .filter(|r| r.status == RecordStatus::Active)
            .collect();
        active.sort_by_key(|r| r.number);
        let left_out = active.len().saturating_sub(MAX_RECORDS_ASSIGNED);
        Self {
            shown: active.split_off(left_out),
            left_out,
        }
    }
}

fn records_section(existing: Option<&ExistingTopic<'_>>, records: &ShownRecords<'_>) -> String {
    let Some(existing) = existing else {
        return NOT_PROVIDED.to_owned();
    };
    let total = records.shown.len() + records.left_out;
    let header = (records.left_out > 0)
        .then(|| format!("(showing the {MAX_RECORDS_ASSIGNED} most recent of {total})"));
    let lines = records
        .shown
        .iter()
        .map(|r| {
            let lesson = existing
                .lessons
                .iter()
                .find(|l| l.id == r.lesson_id)
                .map_or_else(|| "?".to_owned(), |l| l.number.to_string());
            format!(
                "- [{}] ({}, lesson {lesson}) {}: {}",
                r.number,
                r.kind.as_str(),
                one_line(&r.title),
                cut(&one_line(&r.body), RECORD_BODY_SHOWN)
            )
        })
        .collect();
    lines_or("None.", header, lines)
}

fn current_skills_section(current: Option<&CurrentSkills<'_>>) -> String {
    let Some(current) = current else {
        return NOT_PROVIDED.to_owned();
    };
    let mut lines = vec![format!("Structure: {}", current.structure.as_str())];
    for branch in current.branches {
        if current.structure == SkillStructure::Tree {
            lines.push(format!(
                "Branch [{}] {}",
                branch.key,
                one_line(&branch.name)
            ));
        }
        lines.extend(
            branch
                .skills
                .iter()
                .filter(|s| s.status == SkillStatus::Active)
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

// ---------- validation ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyKind {
    Skill,
    Branch,
}

impl KeyKind {
    const fn it(self) -> &'static str {
        match self {
            Self::Skill => "skill",
            Self::Branch => "branch",
        }
    }
}

/// What exists outside the model's output, to check it against.
struct Facts {
    /// Numbers of the records shown (the existing-Topic variant only).
    listed: Option<HashSet<u32>>,
    /// Keys of the current active skills and of every stored branch.
    current: HashMap<String, KeyKind>,
    retired: HashSet<String>,
    left_out: usize,
}

struct Parsed {
    warnings: Vec<String>,
    tree: SkillTree,
    assignments: Vec<RecordAssignment>,
}

impl Facts {
    fn of(input: &DecompositionInput<'_>, records: &ShownRecords<'_>) -> Self {
        let mut current = HashMap::new();
        if let Some(c) = &input.current {
            for branch in c.branches {
                // Every stored branch counts, the `main` of a flat map too: the
                // 0030 triggers reject a skill key equal to a branch key (and
                // the reverse), so a clash must reach the repair, not the DB.
                current.insert(branch.key.as_str().to_owned(), KeyKind::Branch);
                for skill in branch
                    .skills
                    .iter()
                    .filter(|s| s.status == SkillStatus::Active)
                {
                    current.insert(skill.key.as_str().to_owned(), KeyKind::Skill);
                }
            }
        }
        Self {
            listed: input
                .existing
                .is_some()
                .then(|| records.shown.iter().map(|r| r.number).collect()),
            current,
            retired: input
                .retired_keys
                .iter()
                .map(|k| k.as_str().to_owned())
                .collect(),
            left_out: records.left_out,
        }
    }

    fn finish(&self, parsed: Parsed) -> Decomposition {
        Decomposition {
            tree: parsed.tree,
            record_assignments: parsed.assignments,
            unassigned_records: self.left_out,
            warnings: parsed.warnings,
        }
    }

    /// The seven checks of the README. Every violation is reported, in Italian,
    /// as `field: message`, so one repair can fix them all.
    fn check(
        &self,
        text: &str,
        schema: &OutputSchema,
        title: &TopicTitle,
        lenient: bool,
    ) -> Result<Parsed, Vec<String>> {
        let mut value = parse_object(text)?;
        // A provider without native schema may leave out a list it does not
        // use: it counts as empty.
        if let Some(object) = value.as_object_mut() {
            for key in ["skills", "branches", "record_assignments"] {
                object.entry(key).or_insert_with(|| json!([]));
            }
        }
        let shape = check_schema(&value, &schema.schema);
        if !shape.is_empty() {
            return Err(shape);
        }
        let mut c = Collector::default();
        let top = list(&value, "skills");
        let branches = list(&value, "branches");
        let is_tree = value["structure"] == "tree";

        // Rule 1: shape.
        if is_tree {
            if !top.is_empty() {
                c.error(
                    "skills",
                    "in un albero deve essere vuoto: le skill stanno nei branch.",
                );
            }
            count(&mut c, "branches", branches.len(), &TREE_BRANCHES, "branch");
        } else {
            if !branches.is_empty() {
                c.error("branches", "in una lista piatta deve essere vuoto.");
            }
            count(&mut c, "skills", top.len(), &FLAT_SKILLS, "skill");
        }

        // Rules 2-4 over skills and branches.
        let flat: Vec<SkillDraft> = top
            .iter()
            .enumerate()
            .filter_map(|(i, s)| c.skill(&format!("skills[{i}]"), s))
            .collect();
        let mut drafts = Vec::new();
        for (i, b) in branches.iter().enumerate() {
            let path = format!("branches[{i}]");
            let key = c.key(&path, b, KeyKind::Branch);
            let name = c.text(&path, b, "name", SKILL_NAME_MAX_CHARS);
            let inner = list(b, "skills");
            count(
                &mut c,
                &format!("{path}.skills"),
                inner.len(),
                &BRANCH_SKILLS,
                "skill",
            );
            let skills: Vec<SkillDraft> = inner
                .iter()
                .enumerate()
                .filter_map(|(j, s)| c.skill(&format!("{path}.skills[{j}]"), s))
                .collect();
            if let (Some(key), Some(name)) = (key, name) {
                drafts.push(BranchDraft { key, name, skills });
            }
        }

        // Rule 5: assignments. Rule 6: continuity with the current skills.
        let assignments = self.assignments(&mut c, &list(&value, "record_assignments"));
        self.continuity(&mut c);

        let warnings = if lenient {
            std::mem::take(&mut c.soft)
        } else {
            let soft = std::mem::take(&mut c.soft);
            c.errors.extend(soft);
            Vec::new()
        };
        if !c.errors.is_empty() {
            c.errors.truncate(MAX_REPORTED);
            return Err(c.errors);
        }
        let tree = if is_tree {
            SkillTree::tree(drafts)
        } else {
            SkillTree::flat(title, flat)
        }
        .map_err(|e| vec![format!("struttura: {e:?}")])?;
        Ok(Parsed {
            warnings,
            tree,
            assignments,
        })
    }

    fn assignments(&self, c: &mut Collector, items: &[Value]) -> Vec<RecordAssignment> {
        let Some(listed) = &self.listed else {
            if !items.is_empty() {
                c.error(
                    "record_assignments",
                    "deve essere vuoto: nel contesto non ci sono record elencati.",
                );
            }
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for (i, item) in items.iter().enumerate() {
            let at = format!("record_assignments[{i}]");
            let number = item["record_id"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| listed.contains(n));
            match number {
                None => c.error(
                    &format!("{at}.record_id"),
                    &format!("il record {} non è tra quelli elencati.", item["record_id"]),
                ),
                Some(n) if !seen.insert(n) => c.error(
                    &format!("{at}.record_id"),
                    &format!("il record {n} è assegnato più di una volta."),
                ),
                Some(_) => {}
            }
            let raw = item["skill_key"].as_str().unwrap_or_default();
            let key = match c.kinds.get(raw) {
                Some((KeyKind::Skill, _)) => SkillKey::parse(raw).ok(),
                Some((KeyKind::Branch, _)) => {
                    c.error(
                        &format!("{at}.skill_key"),
                        &format!(
                            "«{}» è la chiave di un branch: assegna il record a una skill.",
                            shown(raw)
                        ),
                    );
                    None
                }
                None => {
                    c.error(
                        &format!("{at}.skill_key"),
                        &format!(
                            "«{}» non è la chiave di nessuna skill di questa scomposizione.",
                            shown(raw)
                        ),
                    );
                    None
                }
            };
            if let (Some(record_number), Some(skill_key)) = (number, key) {
                out.push(RecordAssignment {
                    record_number,
                    skill_key,
                });
            }
        }
        let mut missing: Vec<u32> = listed.difference(&seen).copied().collect();
        missing.sort_unstable();
        if !missing.is_empty() {
            let list: Vec<String> = missing.iter().take(20).map(u32::to_string).collect();
            c.error(
                "record_assignments",
                &format!(
                    "mancano {} record: serve un'assegnazione per ognuno ({}{}).",
                    missing.len(),
                    list.join(", "),
                    if missing.len() > 20 { ", ..." } else { "" }
                ),
            );
        }
        out
    }

    /// A surviving key keeps its role; a new key must not be a retired one.
    fn continuity(&self, c: &mut Collector) {
        let mut found = Vec::new();
        for (key, (kind, path)) in &c.kinds {
            match self.current.get(key) {
                Some(was) if was != kind => found.push((
                    path.clone(),
                    format!(
                        "la chiave «{key}» era un {} nella struttura attuale e non può diventare un {}.",
                        was.it(),
                        kind.it()
                    ),
                )),
                None if self.retired.contains(key) => found.push((
                    path.clone(),
                    format!(
                        "la chiave «{key}» è di una skill ritirata dell'argomento: scegline una nuova."
                    ),
                )),
                _ => {}
            }
        }
        found.sort();
        for (path, message) in found {
            c.error(&path, &message);
        }
    }
}

fn list(value: &Value, key: &str) -> Vec<Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn shown(raw: &str) -> String {
    raw.chars().take(60).collect()
}

fn count(
    c: &mut Collector,
    field: &str,
    n: usize,
    allowed: &std::ops::RangeInclusive<usize>,
    what: &str,
) {
    if !allowed.contains(&n) {
        c.error(
            field,
            &format!(
                "servono da {} a {} {what}, ce ne sono {n}.",
                allowed.start(),
                allowed.end()
            ),
        );
    }
}

/// Lowercase, accents and punctuation removed (deleted, not turned into a
/// space), spaces collapsed. The one rule for "same name" in the Validator and
/// in the eval checks.
#[must_use]
pub fn normalise_skill_name(name: &str) -> String {
    let folded: String = name
        .chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à'..='å' => 'a',
            'ç' => 'c',
            'è'..='ë' => 'e',
            'ì'..='ï' => 'i',
            'ñ' => 'n',
            'ò'..='ö' | 'ø' => 'o',
            'ù'..='ü' => 'u',
            'ý' | 'ÿ' => 'y',
            other => other,
        })
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Default)]
struct Collector {
    errors: Vec<String>,
    /// Rule 4: errors on the first pass, warnings after the repair.
    soft: Vec<String>,
    /// Key space of skills and branches: key to (kind, where first seen).
    kinds: HashMap<String, (KeyKind, String)>,
    /// Folded name to where it was first seen.
    names: HashMap<String, String>,
}

impl Collector {
    fn error(&mut self, field: &str, message: &str) {
        self.errors.push(format!("{field}: {message}"));
    }

    /// Trimmed text of `field`, 1 to `max` characters.
    fn text(&mut self, path: &str, item: &Value, field: &str, max: usize) -> Option<String> {
        let text = item[field].as_str().unwrap_or_default().trim();
        let n = text.chars().count();
        let at = format!("{path}.{field}");
        if n == 0 {
            self.error(&at, "è vuoto.");
            None
        } else if n > max {
            self.error(&at, &format!("ha {n} caratteri, il massimo è {max}."));
            None
        } else {
            Some(text.to_owned())
        }
    }

    /// Rule 2: a valid key, not `main`, unique across skills and branches.
    fn key(&mut self, path: &str, item: &Value, kind: KeyKind) -> Option<String> {
        let raw = item["key"].as_str().unwrap_or_default();
        let at = format!("{path}.key");
        if SkillKey::parse(raw).is_err() {
            self.error(
                &at,
                &format!("la chiave «{}» non rispetta [a-z0-9_]{{1,40}}", shown(raw)),
            );
            return None;
        }
        if raw == FLAT_BRANCH_KEY {
            self.error(&at, "la chiave «main» è riservata: la crea il backend.");
            return None;
        }
        if let Some((was, first)) = self.kinds.get(raw) {
            let message = format!(
                "la chiave «{raw}» è già usata da {first} ({}): le chiavi sono uniche tra skill e branch.",
                was.it()
            );
            self.error(&at, &message);
            return None;
        }
        self.kinds.insert(raw.to_owned(), (kind, at));
        Some(raw.to_owned())
    }

    fn skill(&mut self, path: &str, item: &Value) -> Option<SkillDraft> {
        let key = self.key(path, item, KeyKind::Skill);
        let name = self.text(path, item, "name", SKILL_NAME_MAX_CHARS);
        let description = self.text(path, item, "description", SKILL_DESCRIPTION_MAX_CHARS);
        if let Some(name) = &name {
            let at = format!("{path}.name");
            let first = normalise_skill_name(name)
                .split(' ')
                .next()
                .unwrap_or_default()
                .to_owned();
            if VAGUE_NAME_VERBS.contains(&first.as_str()) {
                self.soft.push(format!("{at}: il nome inizia con «{first}»: usa un verbo concreto (decide, predict, fix, write...)."));
            }
            let folded = normalise_skill_name(name);
            if let Some(other) = self.names.get(&folded) {
                let message =
                    format!("il nome è uguale a quello di {other}: ogni skill ha un nome diverso.");
                self.error(&at, &message);
            } else {
                self.names.insert(folded, path.to_owned());
            }
        }
        Some(SkillDraft {
            key: key?,
            name: name?,
            description: description?,
        })
    }
}
