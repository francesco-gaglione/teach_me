//! Skill decomposition against the fake provider: the three input variants,
//! each of the README's rules triggering a repair, and the repair that fails.

use std::sync::Arc;

use domain::llm::{LlmEvent, LlmRole};
use domain::skill::{BranchDraft, SkillDraft, SkillStructure, SkillTree};
use domain::{
    ContentLanguage, JobErrorCode, LearningRecord, LearningRecordId, Lesson, LessonId,
    LessonStatus, MissionContent, RecordKind, RecordStatus, Resource, ResourceId, ResourceKind,
    SkillKey, SourceType, TopicId, TopicTitle,
};
use serde_json::{Value, json};
use time::macros::datetime;
use uuid::Uuid;

use crate::fakes::{FakeLlm, Step};
use crate::prompts::skill_prompts;
use crate::skill_decomposition::{
    CurrentSkills, Decomposition, DecompositionError, DecompositionInput, ExistingTopic,
    MAX_RECORDS_ASSIGNED, SkillDecomposer, VAGUE_NAME_VERBS, normalise_skill_name,
};
use crate::structured::{Spent, final_text};

fn uuid(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn lesson(number: u32) -> Lesson {
    Lesson {
        quality_warnings: Vec::new(),
        id: LessonId::new(uuid(u128::from(number))),
        topic_id: TopicId::new(uuid(1)),
        number,
        title: format!("Lesson {number}"),
        objective: "Do a thing".into(),
        estimated_minutes: 10,
        status: LessonStatus::Completed,
        catalog_version: 1,
        mission_version: 1,
        tutoring_mode: domain::TopicMode::Standard,
        kind: domain::LessonKind::Lesson,
        branch_key: None,
        skill_keys: vec![],
        assessment_result: None,
        created_at: datetime!(2026-11-09 10:00 UTC),
        completed_at: None,
    }
}

fn record(number: u32, status: RecordStatus) -> LearningRecord {
    LearningRecord {
        skill_key: None,
        id: LearningRecordId::new(uuid(1000 + u128::from(number))),
        topic_id: TopicId::new(uuid(1)),
        number,
        kind: RecordKind::Demonstrated,
        title: format!("Record {number}"),
        body: "Used it\ncorrectly".into(),
        evidence: "e".into(),
        status,
        superseded_by: None,
        lesson_id: LessonId::new(uuid(1)),
        created_at: datetime!(2026-11-09 10:00 UTC),
    }
}

fn resource(kind: ResourceKind, url: Option<&str>, title: &str) -> Resource {
    Resource {
        id: ResourceId::new(uuid(7)),
        topic_id: TopicId::new(uuid(1)),
        kind,
        source_type: SourceType::Documentation,
        title: title.into(),
        url: url.map(str::to_owned),
        language: "en".into(),
        annotation: "Official book.".into(),
        use_for: "the rules".into(),
        document_id: None,
        created_at: datetime!(2026-11-09 10:00 UTC),
    }
}

/// Everything an input borrows from.
struct Fx {
    title: TopicTitle,
    mission: MissionContent,
    resources: Vec<Resource>,
    lessons: Vec<Lesson>,
    records: Vec<LearningRecord>,
    existing: bool,
    current: Option<SkillTree>,
    retired: Vec<SkillKey>,
}

impl Fx {
    fn new() -> Self {
        Self {
            title: TopicTitle::parse("Rust ownership").unwrap(),
            mission: MissionContent::parse(
                "Write safe Rust",
                "knows C",
                &["Fix borrow errors".to_owned()],
                &[],
                &[],
            )
            .unwrap(),
            resources: vec![resource(
                ResourceKind::Knowledge,
                Some("https://doc.rust-lang.org/book/"),
                "The Book",
            )],
            lessons: Vec::new(),
            records: Vec::new(),
            existing: false,
            current: None,
            retired: Vec::new(),
        }
    }

    /// Variant b with records 1, 2, 3.
    fn existing(mut self) -> Self {
        self.existing = true;
        self.lessons = vec![lesson(1)];
        self.records = (1..=3).map(|n| record(n, RecordStatus::Active)).collect();
        self
    }

    /// Variant c: a tree of branches `foundations` (a1-a3) and `advanced` (b1-b3).
    fn with_current(mut self) -> Self {
        let branch = |key: &str, p: &str| BranchDraft {
            key: key.into(),
            name: key.into(),
            skills: (1..=3)
                .map(|i| SkillDraft {
                    key: format!("{p}{i}"),
                    name: format!("Skill {p}{i}"),
                    description: "d".into(),
                })
                .collect(),
        };
        self.current = Some(
            SkillTree::tree(vec![branch("foundations", "a"), branch("advanced", "b")]).unwrap(),
        );
        self
    }

    fn input(&self) -> DecompositionInput<'_> {
        DecompositionInput {
            topic_title: &self.title,
            language: ContentLanguage::En,
            mission: &self.mission,
            resources: &self.resources,
            existing: self.existing.then_some(ExistingTopic {
                lessons: &self.lessons,
                records: &self.records,
            }),
            current: self.current.as_ref().map(|t| CurrentSkills {
                structure: t.structure(),
                branches: t.branches(),
            }),
            retired_keys: &self.retired,
        }
    }
}

fn skill(key: &str, name: &str) -> Value {
    json!({"key": key, "name": name, "description": "Answer one question about it."})
}

fn flat_output() -> Value {
    json!({
        "structure": "flat",
        "skills": (0..6).map(|i| skill(&format!("k{i}"), &format!("Predict outcome {i}"))).collect::<Vec<_>>(),
        "branches": [],
        "record_assignments": []
    })
}

fn tree_output() -> Value {
    let branch = |key: &str| {
        json!({
            "key": key,
            "name": format!("Branch {key}"),
            "skills": (0..3).map(|i| skill(&format!("{key}_{i}"), &format!("Fix case {key} {i}"))).collect::<Vec<_>>()
        })
    };
    json!({
        "structure": "tree",
        "skills": [],
        "branches": [branch("foundations"), branch("advanced")],
        "record_assignments": []
    })
}

fn assignments(output: &mut Value, pairs: &[(u32, &str)]) {
    output["record_assignments"] = pairs
        .iter()
        .map(|(n, k)| json!({"record_id": n, "skill_key": k}))
        .collect();
}

fn reply(value: &Value) -> Vec<Step> {
    vec![Step::Event(LlmEvent::TextDelta {
        block: 0,
        text: value.to_string(),
    })]
}

async fn run(
    fx: &Fx,
    replies: &[&Value],
) -> (Result<Decomposition, DecompositionError>, Arc<FakeLlm>) {
    let llm = FakeLlm::with(replies.iter().map(|v| reply(v)).collect());
    let decomposer = SkillDecomposer::new(llm.clone(), skill_prompts());
    let result = decomposer
        .decompose(&fx.input(), &mut Spent::default())
        .await;
    (result, llm)
}

fn request_text(llm: &FakeLlm, call: usize) -> String {
    let requests = llm.requests.lock().unwrap();
    final_text(&requests[call].messages[0])
}

/// The context block (the second one): the static system text also says
/// "Not provided." and must not be counted.
fn system_text(llm: &FakeLlm, call: usize) -> String {
    llm.requests.lock().unwrap()[call].system[1].text.clone()
}

fn both_blocks(llm: &FakeLlm, call: usize) -> String {
    let requests = llm.requests.lock().unwrap();
    requests[call]
        .system
        .iter()
        .map(|b| b.text.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The first answer breaks a rule, the repair is valid: one extra call, and
/// the repair message names the violation.
async fn assert_repaired(fx: &Fx, bad: &Value, good: &Value, snippet: &str) {
    let (result, llm) = run(fx, &[bad, good]).await;
    let requests = llm.requests.lock().unwrap().len();
    assert!(result.is_ok(), "{snippet}: {result:?}");
    assert_eq!(requests, 2, "{snippet}");
    let repair = request_text(&llm, 1);
    assert!(repair.contains(snippet), "{snippet} not in:\n{repair}");
    assert_eq!(both_blocks(&llm, 0), both_blocks(&llm, 1), "{snippet}");
    assert_eq!(llm.requests.lock().unwrap()[1].role, LlmRole::Skills);
}

#[tokio::test]
async fn a_valid_flat_list_gets_the_main_branch_named_after_the_topic() {
    let fx = Fx::new();
    let (result, llm) = run(&fx, &[&flat_output()]).await;
    let d = result.unwrap();
    assert_eq!(d.tree.structure(), SkillStructure::Flat);
    let branch = &d.tree.branches()[0];
    assert_eq!(
        (branch.key.as_str(), branch.name.as_str()),
        ("main", "Rust ownership")
    );
    assert_eq!(branch.skills.len(), 6);
    assert_eq!(branch.skills[2].position, 2);
    assert_eq!(d.record_assignments.len(), 0);
    assert_eq!(d.unassigned_records, 0);
    assert_eq!(llm.requests.lock().unwrap().len(), 1);
    // The new-Topic context: the three optional sections are not provided and
    // the mission and the source fill their places.
    let system = system_text(&llm, 0);
    assert!(system.contains("Title: \"Rust ownership\""));
    assert!(system.contains("- The Book — Official book. Use for: the rules"));
    assert!(system.contains("Starting point: knows C"));
    assert!(system.contains("Constraints:\n- nessuno"));
    assert_eq!(system.matches("Not provided.").count(), 3);
    assert!(
        !system.contains("https://"),
        "sources are cited by title only"
    );
    let requests = llm.requests.lock().unwrap();
    assert!(requests[0].system[0].cache_breakpoint);
    assert!(matches!(
        requests[0].output,
        domain::llm::OutputFormat::JsonSchema { .. }
    ));
}

#[tokio::test]
async fn a_valid_tree_keeps_the_order_of_branches_and_skills() {
    let (result, _) = run(&Fx::new(), &[&tree_output()]).await;
    let d = result.unwrap();
    assert_eq!(d.tree.structure(), SkillStructure::Tree);
    let keys: Vec<&str> = d.tree.branches().iter().map(|b| b.key.as_str()).collect();
    assert_eq!(keys, ["foundations", "advanced"]);
    assert_eq!(d.tree.branches()[1].position, 1);
    assert_eq!(d.tree.branches()[1].skills[2].key.as_str(), "advanced_2");
}

#[tokio::test]
async fn a_list_the_provider_leaves_out_counts_as_empty() {
    let mut output = flat_output();
    output.as_object_mut().unwrap().remove("branches");
    output.as_object_mut().unwrap().remove("record_assignments");
    assert!(run(&Fx::new(), &[&output]).await.0.is_ok());
}

#[tokio::test]
#[allow(clippy::too_many_lines)] // two tables of cases
async fn each_flat_and_tree_rule_triggers_a_repair() {
    type Edit = fn(&mut Value);
    let flat: Vec<(&str, Edit, &str)> = vec![
        (
            "few skills",
            |v| v["skills"].as_array_mut().unwrap().truncate(3),
            "skills: servono da 4 a 10 skill, ce ne sono 3",
        ),
        (
            "many skills",
            |v| {
                let extra: Vec<Value> = (6..11)
                    .map(|i| skill(&format!("k{i}"), &format!("Predict outcome {i}")))
                    .collect();
                v["skills"].as_array_mut().unwrap().extend(extra);
            },
            "ce ne sono 11",
        ),
        (
            "branches in a flat list",
            |v| v["branches"] = tree_output()["branches"].clone(),
            "branches: in una lista piatta deve essere vuoto",
        ),
        (
            "uppercase key",
            |v| v["skills"][3]["key"] = json!("Main"),
            "skills[3].key: la chiave «Main» non rispetta [a-z0-9_]{1,40}",
        ),
        (
            "key with a dash",
            |v| v["skills"][1]["key"] = json!("a-b"),
            "skills[1].key: la chiave «a-b» non rispetta",
        ),
        (
            "key too long",
            |v| v["skills"][1]["key"] = json!("a".repeat(41)),
            "skills[1].key",
        ),
        (
            "reserved main",
            |v| v["skills"][0]["key"] = json!("main"),
            "skills[0].key: la chiave «main» è riservata",
        ),
        (
            "repeated key",
            |v| v["skills"][1]["key"] = json!("k0"),
            "skills[1].key: la chiave «k0» è già usata da skills[0].key",
        ),
        (
            "long name",
            |v| v["skills"][2]["name"] = json!("x".repeat(81)),
            "skills[2].name: ha 81 caratteri, il massimo è 80",
        ),
        (
            "empty name",
            |v| v["skills"][2]["name"] = json!("  "),
            "skills[2].name: è vuoto",
        ),
        (
            "empty description",
            |v| v["skills"][4]["description"] = json!(""),
            "skills[4].description: è vuoto",
        ),
        (
            "long description",
            |v| v["skills"][4]["description"] = json!("d".repeat(301)),
            "skills[4].description: ha 301 caratteri",
        ),
        (
            "same name once normalised",
            |v| v["skills"][2]["name"] = json!("  PREDICT  outcome, 1! "),
            "skills[2].name: il nome è uguale a quello di skills[1]",
        ),
        (
            "accents folded",
            |v| {
                v["skills"][0]["name"] = json!("Calcolare è");
                v["skills"][1]["name"] = json!("calcolare e");
            },
            "skills[1].name: il nome è uguale",
        ),
        (
            "understand",
            |v| v["skills"][5]["name"] = json!("Understand ownership"),
            "skills[5].name: il nome inizia con «understand»",
        ),
        (
            "capire",
            |v| v["skills"][5]["name"] = json!("Capire i prestiti"),
            "il nome inizia con «capire»",
        ),
        (
            "imparare",
            |v| v["skills"][5]["name"] = json!("imparare: le regole"),
            "il nome inizia con «imparare»",
        ),
        (
            "assignments without records",
            |v| assignments(v, &[(1, "k0")]),
            "record_assignments: deve essere vuoto",
        ),
    ];
    for (_, edit, snippet) in flat {
        let mut bad = flat_output();
        edit(&mut bad);
        assert_repaired(&Fx::new(), &bad, &flat_output(), snippet).await;
    }

    let tree: Vec<(&str, Edit, &str)> = vec![
        (
            "skills in a tree",
            |v| v["skills"] = json!([skill("z", "Fix z")]),
            "skills: in un albero deve essere vuoto",
        ),
        (
            "one branch",
            |v| v["branches"].as_array_mut().unwrap().truncate(1),
            "branches: servono da 2 a 5 branch, ce ne sono 1",
        ),
        (
            "thin branch",
            |v| {
                v["branches"][1]["skills"]
                    .as_array_mut()
                    .unwrap()
                    .truncate(2);
            },
            "branches[1].skills: servono da 3 a 8 skill, ce ne sono 2",
        ),
        (
            "skill with a branch key",
            |v| v["branches"][0]["skills"][0]["key"] = json!("advanced"),
            "branches[1].key: la chiave «advanced» è già usata da branches[0].skills[0].key (skill)",
        ),
        (
            "main as a branch",
            |v| v["branches"][0]["key"] = json!("main"),
            "branches[0].key: la chiave «main» è riservata",
        ),
        (
            "long branch name",
            |v| v["branches"][0]["name"] = json!("x".repeat(81)),
            "branches[0].name: ha 81 caratteri",
        ),
        (
            "vague skill in a branch",
            |v| v["branches"][1]["skills"][1]["name"] = json!("Know the basics"),
            "branches[1].skills[1].name: il nome inizia con «know»",
        ),
    ];
    for (_, edit, snippet) in tree {
        let mut bad = tree_output();
        edit(&mut bad);
        assert_repaired(&Fx::new(), &bad, &tree_output(), snippet).await;
    }
}

#[tokio::test]
async fn the_records_of_an_existing_topic_must_all_be_assigned_once_to_a_skill() {
    let fx = Fx::new().existing();
    let mut good = flat_output();
    assignments(&mut good, &[(1, "k0"), (2, "k1"), (3, "k1")]);
    let (result, llm) = run(&fx, &[&good]).await;
    let d = result.unwrap();
    let pairs: Vec<(u32, &str)> = d
        .record_assignments
        .iter()
        .map(|a| (a.record_number, a.skill_key.as_str()))
        .collect();
    assert_eq!(pairs, [(1, "k0"), (2, "k1"), (3, "k1")]);
    let system = system_text(&llm, 0);
    assert!(system.contains("- lesson 1 · completed · \"Lesson 1\": Do a thing"));
    // Line breaks of the body are flattened; the lesson number is looked up.
    assert!(system.contains("- [2] (demonstrated, lesson 1) Record 2: Used it correctly"));
    assert_eq!(system.matches("Not provided.").count(), 1);

    let cases: Vec<(&[(u32, &str)], &str)> = vec![
        (
            &[(1, "k0"), (2, "k1")],
            "record_assignments: mancano 1 record",
        ),
        (
            &[(1, "k0"), (2, "k1"), (3, "k1"), (3, "k2")],
            "il record 3 è assegnato più di una volta",
        ),
        (
            &[(1, "k0"), (2, "k1"), (9, "k1")],
            "record_assignments[2].record_id: il record 9 non è tra quelli elencati",
        ),
        (
            &[(1, "k0"), (2, "k1"), (3, "nope")],
            "«nope» non è la chiave di nessuna skill",
        ),
    ];
    for (pairs, snippet) in cases {
        let mut bad = flat_output();
        assignments(&mut bad, pairs);
        assert_repaired(&fx, &bad, &good, snippet).await;
    }

    // A branch is not a place for a record.
    let mut tree_good = tree_output();
    assignments(
        &mut tree_good,
        &[(1, "foundations_0"), (2, "advanced_0"), (3, "advanced_1")],
    );
    let mut bad = tree_output();
    assignments(
        &mut bad,
        &[(1, "foundations"), (2, "advanced_0"), (3, "advanced_1")],
    );
    assert_repaired(&fx, &bad, &tree_good, "è la chiave di un branch").await;
    assert!(run(&fx, &[&tree_good]).await.0.is_ok());
}

#[tokio::test]
async fn an_incomplete_assignment_that_the_repair_does_not_fix_is_an_error() {
    let fx = Fx::new().existing();
    let mut bad = flat_output();
    assignments(&mut bad, &[(1, "k0")]);
    let (result, llm) = run(&fx, &[&bad, &bad]).await;
    let error = result.unwrap_err();
    assert_eq!(error.job_code(), JobErrorCode::InvalidOutput);
    assert!(
        matches!(&error, DecompositionError::InvalidOutput(v) if v[0].contains("mancano 2 record"))
    );
    assert_eq!(llm.requests.lock().unwrap().len(), 2, "one repair, no more");
}

#[tokio::test]
async fn only_active_records_are_shown_and_the_ones_over_the_cap_are_counted() {
    let mut fx = Fx::new().existing();
    let total = MAX_RECORDS_ASSIGNED + 2;
    fx.records = (1..=u32::try_from(total).unwrap())
        .map(|n| record(n, RecordStatus::Active))
        .collect();
    fx.records.push(record(9999, RecordStatus::Superseded));
    let first_shown = 3; // 202 active: the two oldest are left out
    let mut output = flat_output();
    let all: Vec<(u32, &str)> = (first_shown..=u32::try_from(total).unwrap())
        .map(|n| (n, "k0"))
        .collect();
    assignments(&mut output, &all);
    let (result, llm) = run(&fx, &[&output]).await;
    let d = result.unwrap();
    assert_eq!(d.record_assignments.len(), MAX_RECORDS_ASSIGNED);
    assert_eq!(d.unassigned_records, 2);
    let system = system_text(&llm, 0);
    assert!(system.contains("(showing the 200 most recent of 202)"));
    assert!(system.contains("- [3] (") && system.contains("- [202] ("));
    assert!(!system.contains("- [2] (") && !system.contains("9999"));

    // No active record: "None." and nothing to assign.
    fx.records.clear();
    let (result, llm) = run(&fx, &[&flat_output()]).await;
    assert!(result.is_ok());
    assert!(
        system_text(&llm, 0)
            .contains("## Active learning records (what the learner has shown)\nNone.")
    );
}

#[tokio::test]
async fn a_mission_change_keeps_current_keys_and_avoids_retired_ones() {
    let mut fx = Fx::new().with_current();
    fx.retired = vec![SkillKey::parse("old_one").unwrap()];
    let mut good = tree_output();
    good["branches"][0]["key"] = json!("foundations");
    good["branches"][0]["skills"][0]["key"] = json!("a1");
    let (result, llm) = run(&fx, &[&good]).await;
    assert!(result.is_ok());
    let system = system_text(&llm, 0);
    assert!(
        system.contains("Structure: tree\nBranch [foundations] foundations\n- [a1] Skill a1: d")
    );
    assert!(system.contains("Branch [advanced] advanced"));
    // Records and lessons are not part of this variant.
    assert_eq!(system.matches("Not provided.").count(), 2);

    // A current skill key reused as a branch key, and the opposite.
    let mut bad = good.clone();
    bad["branches"][1]["key"] = json!("a2");
    assert_repaired(
        &fx,
        &bad,
        &good,
        "la chiave «a2» era un skill nella struttura attuale e non può diventare un branch",
    )
    .await;
    let mut bad = good.clone();
    bad["branches"][0]["skills"][1]["key"] = json!("advanced");
    assert_repaired(&fx, &bad, &good, "la chiave «advanced» era un branch").await;
    // A new key equal to a retired one.
    let mut bad = good.clone();
    bad["branches"][0]["skills"][2]["key"] = json!("old_one");
    assert_repaired(
        &fx,
        &bad,
        &good,
        "la chiave «old_one» è di una skill ritirata",
    )
    .await;
    // Dropping a skill or renaming the structure is fine: only reuse is not.
    let flat = flat_output();
    assert!(run(&fx, &[&flat]).await.0.is_ok());
}

/// A flat map is stored under the branch `main`: a tree that reuses that key
/// for a skill (or any key the flat map holds under another role) is a
/// validation problem for the repair, never a database error.
#[tokio::test]
async fn a_stored_flat_map_keys_clash_with_a_new_tree_goes_to_the_repair() {
    let mut fx = Fx::new();
    let skills = (0..6)
        .map(|i| SkillDraft {
            key: format!("k{i}"),
            name: format!("Skill {i}"),
            description: "d".into(),
        })
        .collect();
    fx.current = Some(SkillTree::flat(&fx.title, skills).unwrap());
    let good = tree_output();
    let mut bad = good.clone();
    bad["branches"][0]["skills"][0]["key"] = json!("main");
    assert_repaired(&fx, &bad, &good, "«main»").await;
    // The stored branch key `main` cannot come back as a skill, nor a stored
    // skill key as a branch.
    let mut bad = good.clone();
    bad["branches"][0]["key"] = json!("k3");
    assert_repaired(&fx, &bad, &good, "la chiave «k3» era un skill").await;
}

#[tokio::test]
async fn records_and_current_skills_together_are_refused_without_calling_the_model() {
    let fx = Fx::new().existing().with_current();
    let (result, llm) = run(&fx, &[&flat_output()]).await;
    assert_eq!(result.unwrap_err(), DecompositionError::ConflictingVariants);
    assert!(llm.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn only_knowledge_sources_with_an_https_url_are_listed() {
    let mut fx = Fx::new();
    fx.resources = vec![
        resource(
            ResourceKind::Community,
            Some("https://forum.example/"),
            "Forum",
        ),
        resource(
            ResourceKind::Knowledge,
            Some("http://plain.example/"),
            "Plain",
        ),
        resource(ResourceKind::Knowledge, None, "No url"),
        resource(ResourceKind::Knowledge, Some("https://a.example/"), "Kept"),
    ];
    let (_, llm) = run(&fx, &[&flat_output()]).await;
    let system = system_text(&llm, 0);
    assert!(system.contains("- Kept —") && !system.contains("Forum") && !system.contains("Plain"));
    fx.resources.clear();
    let (_, llm) = run(&fx, &[&flat_output()]).await;
    assert!(system_text(&llm, 0).contains("## Researched sources\nNone."));
}

#[tokio::test]
async fn a_failing_provider_is_an_upstream_error() {
    let llm = FakeLlm::with(vec![vec![Step::Fail(
        domain::ChatErrorCode::UpstreamFailed,
    )]]);
    let fx = Fx::new();
    let error = SkillDecomposer::new(llm, skill_prompts())
        .decompose(&fx.input(), &mut Spent::default())
        .await
        .unwrap_err();
    assert_eq!(
        error,
        DecompositionError::Upstream(JobErrorCode::UpstreamFailed)
    );
}

#[tokio::test]
async fn text_that_is_not_the_schema_is_repaired_too() {
    let (result, llm) = run(&Fx::new(), &[&json!({"structure": "blob"}), &flat_output()]).await;
    assert!(result.is_ok());
    assert!(request_text(&llm, 1).contains("deve essere uno tra"));
}

#[tokio::test]
async fn a_vague_verb_left_after_the_repair_is_a_warning_not_an_error() {
    let mut vague = flat_output();
    vague["skills"][0]["name"] = json!("Understanding borrowing");
    // The first pass repairs it; if the repair keeps it, it is accepted.
    let (result, llm) = run(&Fx::new(), &[&vague, &vague]).await;
    let d = result.unwrap();
    assert_eq!(llm.requests.lock().unwrap().len(), 2);
    assert_eq!(d.warnings.len(), 1);
    assert!(d.warnings[0].starts_with("skills[0].name: il nome inizia con «understanding»"));
    // A clean answer has none.
    let (result, _) = run(&Fx::new(), &[&flat_output()]).await;
    assert_eq!(result.unwrap().warnings.len(), 0);
    // A hard violation next to it is still an error after the repair.
    let mut both = vague.clone();
    both["skills"][1]["key"] = json!("Bad");
    let (result, _) = run(&Fx::new(), &[&both, &both]).await;
    assert!(matches!(result, Err(DecompositionError::InvalidOutput(_))));
}

#[test]
fn names_are_compared_without_punctuation_or_accents() {
    assert_eq!(
        normalise_skill_name("  Calcolare l'è  X-Y! "),
        "calcolare le xy"
    );
    assert_eq!(normalise_skill_name("Più"), "piu");
    assert!(VAGUE_NAME_VERBS.contains(&"learning") && VAGUE_NAME_VERBS.contains(&"imparare"));
}

#[tokio::test]
async fn lessons_beyond_twenty_are_cut_and_a_record_of_a_missing_lesson_shows_a_question_mark() {
    let mut fx = Fx::new().existing();
    fx.lessons = (1..=22).map(lesson).collect();
    // Record 1 points to lesson 1, which exists; record 2 to one that does not.
    fx.records[1].lesson_id = LessonId::new(uuid(777));
    fx.records[2].body = format!("{}{}", "x".repeat(400), "tail");
    let mut output = flat_output();
    assignments(&mut output, &[(1, "k0"), (2, "k0"), (3, "k0")]);
    let (_, llm) = run(&fx, &[&output]).await;
    let system = system_text(&llm, 0);
    assert!(system.contains("(showing the 20 most recent of 22)"));
    assert!(system.contains("- lesson 3 ·") && !system.contains("- lesson 2 ·"));
    assert!(system.contains("- [1] (demonstrated, lesson 1) Record 1"));
    assert!(system.contains("- [2] (demonstrated, lesson ?) Record 2"));
    let cut = format!("{}…", "x".repeat(400));
    assert!(system.contains(&cut) && !system.contains("tail"));
}

#[tokio::test]
async fn a_retired_key_that_survives_the_repair_is_an_error() {
    let mut fx = Fx::new();
    fx.retired = vec![SkillKey::parse("k2").unwrap()];
    let (result, llm) = run(&fx, &[&flat_output(), &flat_output()]).await;
    assert_eq!(llm.requests.lock().unwrap().len(), 2);
    assert!(matches!(&result, Err(DecompositionError::InvalidOutput(v))
        if v[0].contains("la chiave «k2» è di una skill ritirata")));
}
