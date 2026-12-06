//! Skills: the real `SkillDecomposer`. The case is turned into the
//! decomposition's input with real domain values, the decomposer is called
//! once (it repairs once by itself) and its validated result is read back as
//! the JSON the checks and the judge work on. No database: the decomposer
//! reads nothing but its input.

use std::collections::HashMap;

use anyhow::{Context, anyhow, bail};
use application::structured::Spent;
use application::{
    CurrentSkills, Decomposition, DecompositionError, DecompositionInput, ExistingTopic,
    SkillDecomposer,
};
use domain::skill::{BranchDraft, SkillDraft, SkillStructure, SkillTree};
use domain::{
    LearningRecord, LearningRecordId, Lesson, LessonId, LessonStatus, MissionContent, RecordKind,
    RecordStatus, Resource, ResourceId, ResourceKind, SkillKey, SourceType, TopicId, TopicTitle,
};
use serde_json::{Value, json};
use time::OffsetDateTime;
use uuid::Uuid;

use super::Env;
use crate::checks::{Check, run_spec, text_check};
use crate::report::{RoleRun, RunReport, tally};
use crate::structure;
use crate::suite::{Case, Suite, criteria};

/// The suite that is the existing-Topic variant: its cases carry records and
/// lessons, and the Assembler would render an empty list the same way as a
/// new Topic, so the file decides.
const BACKFILL_SUITE: &str = "skills/backfill";

/// Every key the Skills suites may name in `deterministic`.
#[must_use]
pub fn knows_check(key: &str) -> bool {
    structure::SKILL_KEYS.contains(&key)
        || structure::DECOMPOSITION_KEYS.contains(&key)
        || key == structure::SKILL_STABILITY
        || matches!(key, "language" | "must_not_match")
}

fn uuid_of(id: u128) -> Uuid {
    Uuid::from_u128(id)
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array).map_or_default(|a| {
        a.iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    })
}

fn mission_of(case: &Case) -> anyhow::Result<MissionContent> {
    let m = case.get("mission").cloned().unwrap_or(Value::Null);
    MissionContent::parse_stored(
        text(&m, "why"),
        m.get("starting_point").and_then(Value::as_str),
        &strings(m.get("success").or_else(|| m.get("success_criteria"))),
        &strings(m.get("constraints")),
        &strings(m.get("out_of_scope")),
    )
    .map_err(|issues| anyhow!("the mission of the case is not valid: {issues:?}"))
}

fn resources_of(case: &Case, topic: TopicId) -> anyhow::Result<Vec<Resource>> {
    case.array("sources")
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let title = text(r, "title");
            let label = format!("source #{i} (`{title}`) of the case");
            let kind = r.get("kind").and_then(Value::as_str).unwrap_or("knowledge");
            let source_type = r
                .get("source_type")
                .and_then(Value::as_str)
                .unwrap_or("documentation");
            Ok(Resource {
                id: ResourceId::new(
                    Uuid::parse_str(text(r, "resource_id"))
                        .unwrap_or_else(|_| uuid_of(0x7000 + i as u128)),
                ),
                topic_id: topic,
                kind: kind
                    .parse::<ResourceKind>()
                    .map_err(|_| anyhow!("{label}: `kind` {kind:?} is not a resource kind"))?,
                source_type: source_type.parse::<SourceType>().map_err(|_| {
                    anyhow!("{label}: `source_type` {source_type:?} is not a source type")
                })?,
                title: title.to_owned(),
                url: r.get("url").and_then(Value::as_str).map(str::to_owned),
                language: r
                    .get("language")
                    .and_then(Value::as_str)
                    .unwrap_or("en")
                    .to_owned(),
                annotation: text(r, "annotation").to_owned(),
                use_for: text(r, "use_for").to_owned(),
                document_id: None,
                created_at: OffsetDateTime::UNIX_EPOCH,
            })
        })
        .collect()
}

fn lessons_of(case: &Case, topic: TopicId) -> anyhow::Result<Vec<Lesson>> {
    case.array("lessons")
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let number = l
                .get("number")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(u32::try_from(i + 1)?);
            let status = l
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("completed");
            Ok(Lesson {
                quality_warnings: Vec::new(),
                id: LessonId::new(
                    Uuid::parse_str(text(l, "id"))
                        .unwrap_or_else(|_| uuid_of(0x1000 + u128::from(number))),
                ),
                topic_id: topic,
                number,
                title: text(l, "title").to_owned(),
                objective: text(l, "objective").to_owned(),
                estimated_minutes: 10,
                status: status.parse::<LessonStatus>().map_err(|_| {
                    anyhow!(
                        "lesson {number} of the case: `status` {status:?} is not a lesson status"
                    )
                })?,
                catalog_version: 1,
                mission_version: 1,
                kind: domain::LessonKind::Lesson,
                branch_key: None,
                skill_keys: Vec::new(),
                assessment_result: None,
                created_at: OffsetDateTime::UNIX_EPOCH,
                completed_at: None,
                tutoring_mode: domain::TopicMode::Standard,
            })
        })
        .collect()
}

fn records_of(
    case: &Case,
    topic: TopicId,
    lessons: &[Lesson],
) -> anyhow::Result<Vec<LearningRecord>> {
    case.array("records")
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let number = r
                .get("number")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .with_context(|| format!("record #{i} of the case has no `number`"))?;
            let kind = r
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("demonstrated");
            let lesson_number = r.get("lesson_number").and_then(Value::as_u64);
            let lesson_id = lessons
                .iter()
                .find(|l| Some(u64::from(l.number)) == lesson_number)
                .or_else(|| lessons.first())
                .map_or_else(|| LessonId::new(uuid_of(0x1000)), |l| l.id);
            Ok(LearningRecord {
                id: LearningRecordId::new(uuid_of(0x2000 + u128::from(number))),
                topic_id: topic,
                number,
                kind: kind.parse::<RecordKind>().map_err(|_| {
                    anyhow!("record {number} of the case: `kind` {kind:?} is not a record kind")
                })?,
                title: text(r, "title").to_owned(),
                body: text(r, "body").to_owned(),
                evidence: "From the lesson.".to_owned(),
                status: RecordStatus::Active,
                superseded_by: None,
                skill_key: None,
                lesson_id,
                created_at: OffsetDateTime::UNIX_EPOCH,
            })
        })
        .collect()
}

fn drafts(skills: Option<&Value>) -> Vec<SkillDraft> {
    skills
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|s| SkillDraft {
            key: text(s, "key").to_owned(),
            name: text(s, "name").to_owned(),
            description: text(s, "description").to_owned(),
        })
        .collect()
}

/// The case's `current_skills` (variant c) as the tree the backend would hold.
fn current_of(case: &Case, title: &TopicTitle) -> anyhow::Result<Option<SkillTree>> {
    tree_of(case, "current_skills", title)
}

/// The decomposition a case field describes (`{structure, skills | branches}`)
/// as the tree the backend would hold; `None` when the field is absent or null.
/// The Planner suites seed their `skills` field with it.
pub(super) fn tree_of(
    case: &Case,
    field: &str,
    title: &TopicTitle,
) -> anyhow::Result<Option<SkillTree>> {
    let Some(c) = case.get(field).filter(|c| !c.is_null()) else {
        return Ok(None);
    };
    let tree = match c.get("structure").and_then(Value::as_str) {
        Some("flat") => SkillTree::flat(title, drafts(c.get("skills"))),
        Some("tree") => SkillTree::tree(
            c.get("branches")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|b| BranchDraft {
                    key: text(b, "key").to_owned(),
                    name: text(b, "name").to_owned(),
                    skills: drafts(b.get("skills")),
                })
                .collect(),
        ),
        other => bail!("`{field}.structure` must be \"flat\" or \"tree\", found {other:?}"),
    };
    tree.map(Some)
        .map_err(|e| anyhow!("the `{field}` of the case are not a valid map: {e:?}"))
}

/// The decomposition as the JSON of the schema's own shape: `skills` for a
/// flat list, `branches` for a tree, never both. The `main` branch the backend
/// adds to a flat list is not part of what the model wrote, so it is left out.
#[must_use]
pub fn output_json(d: &Decomposition) -> Value {
    let skill = |s: &domain::skill::Skill| json!({"key": s.key.as_str(), "name": s.name, "description": s.description});
    let mut out = match d.tree.structure() {
        SkillStructure::Flat => json!({
            "structure": "flat",
            "skills": d.tree.branches().iter().flat_map(|b| b.skills.iter().map(skill)).collect::<Vec<_>>(),
        }),
        SkillStructure::Tree => json!({
            "structure": "tree",
            "branches": d.tree.branches().iter().map(|b| json!({
                "key": b.key.as_str(),
                "name": b.name,
                "skills": b.skills.iter().map(skill).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        }),
    };
    out["record_assignments"] = d
        .record_assignments
        .iter()
        .map(|a| json!({"record_id": a.record_number, "skill_key": a.skill_key.as_str()}))
        .collect();
    out
}

fn total_skills(output: &Value) -> usize {
    let flat = output
        .get("skills")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let tree: usize = output
        .get("branches")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|b| {
            b.get("skills")
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
        })
        .sum();
    flat + tree
}

/// The name and description of every skill, one per line: what the language
/// check reads (the JSON keys would count as English words).
fn prose(output: &Value) -> String {
    fn add(lines: &mut Vec<String>, s: &Value) {
        lines.push(format!("{}. {}", text(s, "name"), text(s, "description")));
    }
    let mut lines = Vec::new();
    for s in output
        .get("skills")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        add(&mut lines, s);
    }
    for b in output
        .get("branches")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        lines.push(text(b, "name").to_owned());
        for s in b
            .get("skills")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            add(&mut lines, s);
        }
    }
    lines.join("\n")
}

/// `key -> is a branch` of the skills the case already has.
fn previous_roles(case: &Case) -> HashMap<String, bool> {
    let mut roles = HashMap::new();
    let Some(c) = case.get("current_skills") else {
        return roles;
    };
    for s in c
        .get("skills")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        roles.insert(text(s, "key").to_owned(), false);
    }
    for b in c
        .get("branches")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        roles.insert(text(b, "key").to_owned(), true);
        for s in b
            .get("skills")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            roles.insert(text(s, "key").to_owned(), false);
        }
    }
    roles
}

fn describe(e: &DecompositionError) -> String {
    match e {
        DecompositionError::InvalidOutput(violations) => {
            format!("{e}: {}", violations.join("; "))
        }
        other => other.to_string(),
    }
}

pub async fn run(env: &Env, suite: &Suite, case: &Case) -> anyhow::Result<RoleRun> {
    let topic = TopicId::new(uuid_of(1));
    let title_text = case
        .get("topic")
        .and_then(|t| t.get("title"))
        .and_then(Value::as_str)
        .unwrap_or("Argomento");
    let title = TopicTitle::parse(title_text)
        .map_err(|e| anyhow!("the topic title of the case is not valid: {e:?}"))?;
    let mission = mission_of(case)?;
    let resources = resources_of(case, topic)?;
    let lessons = lessons_of(case, topic)?;
    let records = records_of(case, topic, &lessons)?;
    let current = current_of(case, &title)?;
    let retired: Vec<SkillKey> = strings(case.get("retired_keys"))
        .iter()
        .map(|k| SkillKey::parse(k).map_err(|e| anyhow!("retired key {k:?}: {e:?}")))
        .collect::<anyhow::Result<_>>()?;
    let backfill = suite.id == BACKFILL_SUITE;

    let input = DecompositionInput {
        topic_title: &title,
        language: case.content_language(),
        mission: &mission,
        resources: &resources,
        existing: backfill.then_some(ExistingTopic {
            lessons: &lessons,
            records: &records,
        }),
        current: current.as_ref().map(|t| CurrentSkills {
            structure: t.structure(),
            branches: t.branches(),
        }),
        retired_keys: &retired,
    };
    let decomposer = SkillDecomposer::new(env.llm.clone(), application::prompts::skill_prompts());
    let mut spent = Spent::default();
    let decomposition = decomposer
        .decompose(&input, &mut spent)
        .await
        .map_err(|e| anyhow!("the decomposition failed: {}", describe(&e)))?;
    let output = output_json(&decomposition);
    let output_text = output.to_string();

    let language = case.content_language();
    let mut spec = suite.deterministic(case);
    // Cross-run: computed by the runner over the runs of the case.
    spec.remove(structure::SKILL_STABILITY);
    let prose_text = prose(&output);
    let previous = previous_roles(case);
    let mut checks = run_spec(&spec, &output_text, |key, v| {
        Some(match key {
            "language" => text_check(key, v, &prose_text)?,
            structure::SKILL_KEYS_VALID_UNIQUE => structure::skill_keys_valid_unique(v, &output),
            structure::SKILL_COUNTS => structure::skill_counts(v, &output),
            structure::SKILL_SHAPE_EXCLUSIVE => structure::skill_shape_exclusive(v, &output),
            structure::SKILL_TEXT_LENGTHS => structure::skill_text_lengths(v, &output),
            structure::SKILL_NAMES_UNIQUE => structure::skill_names_unique(&output),
            structure::SKILL_NAME_NO_VERB_PREFIX => {
                structure::skill_name_no_verb_prefix(v, &output, language.code())
            }
            structure::SKILL_KEYS_NO_MAIN => structure::skill_keys_no_main(&output),
            structure::SKILL_KEYS_PRESERVED => {
                structure::skill_keys_preserved(v, &output, &previous)
            }
            structure::RECORD_ASSIGNMENTS_COMPLETE => {
                structure::record_assignments_complete(v, &output)
            }
            structure::RECORD_ASSIGNMENT_GROUPS => structure::record_assignment_groups(v, &output),
            _ => return None,
        })
    });
    // `true` and `false` turn a check on or off like elsewhere; a check the
    // suite switched off is not reported.
    checks.retain(|c| spec.get(&c.name).and_then(Value::as_bool) != Some(false));
    for c in &mut checks {
        if let Some(v) = spec.get(&c.name) {
            *c = c.clone().with_severity(v);
        }
    }

    let material = format!(
        "Topic: {title_text}\nMission: {}\nSources (researched): {}\nExisting lessons: {}\nActive learning records (the output's record_id is the number): {}\nCurrent skills (a mission change): {}\nSkill decomposition written by the model (JSON):\n{output_text}",
        case.get("mission").unwrap_or(&Value::Null),
        Value::Array(case.array("sources")),
        Value::Array(case.array("lessons")),
        Value::Array(case.array("records")),
        case.get("current_skills").unwrap_or(&Value::Null),
    );
    let judge = env
        .judge
        .judge_unless_failed(
            crate::checks::any_failed(&checks),
            &material,
            &criteria(case.get("rubric")),
        )
        .await;
    let mut run = RoleRun {
        turns: vec![crate::report::TurnReport {
            label: "decomposition".into(),
            input: String::new(),
            output: output_text,
            checks,
            judge,
            extras: json!({"model_calls": spent.calls}),
        }],
        extras: json!({
            "structure": output["structure"],
            "skills_total": total_skills(&output),
        }),
        ..RoleRun::default()
    };
    run.metrics
        .insert("skills_total".into(), total_skills(&output) as f64);
    run.metrics
        .insert("model_calls".into(), f64::from(spent.calls));
    Ok(run)
}

/// `skill_stability`, across the runs of one case: the structure is the same and
/// the number of skills of the largest and the smallest run differ by at most
/// `skills_delta_max`. The verdict is added to every run, so the case fails as a
/// whole; keys are never compared (the learner confirms them).
pub fn apply_stability(suite: &Suite, case: &Case, runs: &mut [RunReport]) {
    let spec = suite.deterministic(case);
    let Some(spec) = spec.get(structure::SKILL_STABILITY) else {
        return;
    };
    let delta_max = spec
        .get("skills_delta_max")
        .and_then(Value::as_u64)
        .unwrap_or(2);
    let same_structure = spec
        .get("same_structure")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let seen: Vec<(String, u64)> = runs
        .iter()
        .filter_map(|r| {
            Some((
                r.extras.get("structure")?.as_str()?.to_owned(),
                r.extras.get("skills_total")?.as_u64()?,
            ))
        })
        .collect();
    let check = if seen.len() < 2 {
        Check::skipped(
            structure::SKILL_STABILITY,
            "fewer than two completed runs: nothing to compare",
        )
    } else {
        let mut problems = Vec::new();
        if same_structure && seen.iter().any(|(s, _)| *s != seen[0].0) {
            let shapes: Vec<&str> = seen.iter().map(|(s, _)| s.as_str()).collect();
            problems.push(format!("the structure changes between runs: {shapes:?}"));
        }
        let min = seen.iter().map(|(_, n)| *n).min().unwrap_or_default();
        let max = seen.iter().map(|(_, n)| *n).max().unwrap_or_default();
        if max - min > delta_max {
            problems.push(format!(
                "the number of skills goes from {min} to {max}, more than {delta_max} apart"
            ));
        }
        Check::of(structure::SKILL_STABILITY, problems.is_empty(), || {
            problems.join("; ")
        })
    }
    .with_severity(spec);
    for run in runs.iter_mut() {
        let Some(turn) = run.turns.first_mut() else {
            continue;
        };
        turn.checks.push(check.clone());
        (
            run.checks_failed,
            run.checks_warned,
            run.checks_skipped,
            run.rubric_score,
        ) = tally(&run.turns);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::Status;
    use crate::report::{RunStatus, TurnReport};

    fn run(structure: &str, total: u64) -> RunReport {
        RunReport {
            run: 1,
            status: RunStatus::Completed,
            error: None,
            turns: vec![TurnReport {
                label: "decomposition".into(),
                input: String::new(),
                output: String::new(),
                checks: Vec::new(),
                judge: None,
                extras: Value::Null,
            }],
            extras: json!({"structure": structure, "skills_total": total}),
            metrics: std::collections::BTreeMap::default(),
            calls: Vec::new(),
            models: Vec::new(),
            prompt_version: String::new(),
            cost_usd: 0.0,
            judge_cost_usd: 0.0,
            latency_ms: 0,
            checks_failed: 0,
            checks_warned: 0,
            checks_skipped: 0,
            rubric_score: None,
        }
    }

    fn suite() -> (Suite, Case) {
        let suite = Suite::parse(
            "skills/x",
            r#"{"defaults": {"deterministic": {"skill_stability": {"skills_delta_max": 2, "same_structure": true}}},
                "cases": [{"id": "c"}]}"#,
        )
        .unwrap();
        let case = suite.cases[0].clone();
        (suite, case)
    }

    fn verdict(runs: &[RunReport]) -> Status {
        runs[0].turns[0].checks.last().unwrap().status
    }

    #[test]
    fn stability_allows_two_skills_of_spread_and_one_structure() {
        let (suite, case) = suite();
        let mut runs = vec![run("flat", 6), run("flat", 8), run("flat", 7)];
        apply_stability(&suite, &case, &mut runs);
        assert_eq!(verdict(&runs), Status::Pass);
        assert!(runs.iter().all(|r| r.checks_failed == 0));

        let mut runs = vec![run("flat", 5), run("flat", 8), run("flat", 6)];
        apply_stability(&suite, &case, &mut runs);
        assert_eq!(verdict(&runs), Status::Fail);
        assert!(runs.iter().all(|r| r.checks_failed == 1));

        let mut runs = vec![run("flat", 6), run("tree", 6)];
        apply_stability(&suite, &case, &mut runs);
        assert_eq!(verdict(&runs), Status::Fail);
    }

    #[test]
    fn a_single_run_has_nothing_to_compare() {
        let (suite, case) = suite();
        let mut runs = vec![run("flat", 6)];
        apply_stability(&suite, &case, &mut runs);
        assert_eq!(verdict(&runs), Status::Skipped);
    }
}
