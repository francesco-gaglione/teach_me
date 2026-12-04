//! Tests of the Socratic rules (contract §11.4).

use serde_json::{Value, json};

use super::*;
use crate::skill::SkillKey;

fn key(s: &str) -> SkillKey {
    SkillKey::parse(s).expect("test key")
}

fn branch(k: &str, skills: &[&str]) -> SocraticBranch {
    SocraticBranch {
        key: key(k),
        skills: skills.iter().map(|s| key(s)).collect(),
    }
}

fn ctx(kind: SocraticLessonKind, socratic: bool) -> SocraticContext {
    SocraticContext::new(
        vec![
            branch("main_a", &["a1", "a2", "a3"]),
            branch("main_b", &["b1", "b2"]),
        ],
        kind,
        socratic,
    )
}

fn run(doc: &Value, ctx: SocraticContext) -> Vec<(String, &'static str)> {
    let v = LessonValidator::new(
        ValidatorConfig::default(),
        ValidationContext::fixture().with_socratic(ctx),
    );
    v.validate(doc)
        .into_iter()
        .map(|i| (i.path, i.code.as_str()))
        .collect()
}

fn oa(id: &str, skill: Option<&str>, purpose: &str, difficulty: Option<&str>) -> Value {
    let mut b = json!({
        "id": id, "type": "open_answer", "question": "Spiega.", "required": true,
        "purpose": purpose
    });
    if purpose == "integrated" {
        b["rubric_points"] = json!(["Usa la skill A.", "Collega B."]);
    } else {
        b["rubric"] = json!("Deve citare X.");
    }
    if let Some(s) = skill {
        b["skill"] = json!(s);
    }
    if let Some(d) = difficulty {
        b["difficulty"] = json!(d);
    }
    b
}

/// Heading + the blocks given + the blocks every lesson needs.
fn doc(middle: Vec<Value>) -> Value {
    let mut blocks = vec![json!({"id": "h1", "type": "heading", "level": 1, "text": "Titolo"})];
    blocks.extend(middle);
    blocks.push(json!({"id": "src", "type": "primary_source", "source": "book", "why": "Fonte."}));
    blocks.push(json!({"id": "ask", "type": "ask_agent", "prompt_hint": "Spiegami meglio."}));
    json!({
        "catalog_version": 1, "title": "Titolo", "objective": "Obiettivo.",
        "estimated_minutes": 5, "glossary": [],
        "sources": [{"key": "book", "resource_id": null, "title": "B", "url": "https://example.com/b"}],
        "blocks": blocks
    })
}

fn pred() -> Value {
    json!({"id": "pred", "type": "prediction", "prompt": "Cosa pensi succeda?"})
}

fn para() -> Value {
    json!({"id": "p1", "type": "paragraph", "text": "Testo con [^book]."})
}

fn quiz(skill: Option<&str>) -> Value {
    let mut q = json!({
        "id": "q1", "type": "quiz_single", "question": "Quale?", "required": true,
        "options": [
            {"id": "o0", "text": "uno due", "feedback": "No."},
            {"id": "o1", "text": "tre quattro", "feedback": "Sì."},
            {"id": "o2", "text": "cinque sei", "feedback": "No."}
        ],
        "correct": "o1"
    });
    if let Some(s) = skill {
        q["skill"] = json!(s);
    }
    q
}

#[test]
fn without_context_nothing_changes() {
    let d = doc(vec![para(), quiz(None)]);
    let v = LessonValidator::new(ValidatorConfig::default(), ValidationContext::fixture());
    assert_eq!(v.validate(&d), []);
}

#[test]
fn skill_missing_in_both_modes_but_only_with_a_decomposition() {
    let d = doc(vec![para(), quiz(None)]);
    for socratic in [true, false] {
        let found = run(&d, ctx(SocraticLessonKind::Lesson, socratic));
        assert!(
            found.contains(&("/blocks/2/skill".into(), "skill_missing")),
            "{found:?}"
        );
    }
    let none = SocraticContext::new(vec![], SocraticLessonKind::Lesson, false);
    assert_eq!(run(&d, none), []);
    let ok = doc(vec![para(), quiz(Some("a1"))]);
    assert_eq!(run(&ok, ctx(SocraticLessonKind::Lesson, false)), []);
}

#[test]
fn unknown_skill_uses_the_branch_for_diagnostic_and_branch_assessment() {
    let d = doc(vec![para(), quiz(Some("nope"))]);
    assert_eq!(
        run(&d, ctx(SocraticLessonKind::Lesson, false)),
        [("/blocks/2/skill".to_owned(), "unknown_skill")]
    );
    // b1 is a skill of the Topic, but not of the branch of the lesson.
    let d = doc(vec![para(), quiz(Some("b1"))]);
    assert_eq!(run(&d, ctx(SocraticLessonKind::Lesson, false)), []);
    let c = ctx(SocraticLessonKind::BranchAssessment(key("main_a")), false);
    assert_eq!(
        run(&d, c),
        [("/blocks/2/skill".to_owned(), "unknown_skill")]
    );
    let c = ctx(SocraticLessonKind::Diagnostic(key("main_a")), false);
    assert_eq!(
        run(&d, c),
        [("/blocks/2/skill".to_owned(), "unknown_skill")]
    );
}

#[test]
fn difficulty_required_with_diagnostic_and_forbidden_otherwise() {
    // Only with a Socratic context: documents with `difficulty` on a
    // non-diagnostic question stay as they were without one.
    let fixture = |blocks: Vec<Value>| {
        let d = doc(blocks);
        let none = SocraticContext::new(vec![], SocraticLessonKind::Lesson, false);
        let v = LessonValidator::new(
            ValidatorConfig::default(),
            ValidationContext::fixture().with_socratic(none),
        );
        v.validate(&d)
            .into_iter()
            .map(|i| (i.path, i.code.as_str()))
            .collect::<Vec<_>>()
    };
    assert_eq!(fixture(vec![oa("d", None, "diagnostic", Some("hard"))]), []);
    assert_eq!(fixture(vec![oa("d", None, "practice", None)]), []);
    assert_eq!(
        fixture(vec![oa("d", None, "diagnostic", None)]),
        [(
            "/blocks/1/difficulty".to_owned(),
            "open_answer_purpose_fields"
        )]
    );
    assert_eq!(
        fixture(vec![oa("d", None, "assessment", Some("easy"))]),
        [(
            "/blocks/1/difficulty".to_owned(),
            "open_answer_purpose_fields"
        )]
    );
}

#[test]
fn lesson_needs_one_prediction_right_after_the_heading() {
    let c = || ctx(SocraticLessonKind::Lesson, true);
    let ok = doc(vec![pred(), para(), quiz(Some("a1"))]);
    assert_eq!(run(&ok, c()), []);
    let none = doc(vec![para(), quiz(Some("a1"))]);
    assert_eq!(
        run(&none, c()),
        [("/blocks".to_owned(), "socratic_structure")]
    );
    let late = doc(vec![para(), pred(), quiz(Some("a1"))]);
    assert_eq!(
        run(&late, c()),
        [("/blocks/2".to_owned(), "socratic_structure")]
    );
    let mut two = pred();
    two["id"] = json!("pred2");
    let twice = doc(vec![pred(), two, para(), quiz(Some("a1"))]);
    assert_eq!(
        run(&twice, c()),
        [("/blocks".to_owned(), "socratic_structure")]
    );
    // A standard lesson has no such rule.
    let std = ctx(SocraticLessonKind::Lesson, false);
    assert_eq!(run(&none, std), []);
}

#[test]
fn surprise_check_is_at_most_one_on_the_chosen_skill() {
    let c = || ctx(SocraticLessonKind::Lesson, true).with_surprise_check_skill(key("a2"));
    let sc = |id: &str, skill: &str| oa(id, Some(skill), "surprise_check", None);
    let ok = doc(vec![pred(), para(), quiz(Some("a1")), sc("s1", "a2")]);
    assert_eq!(run(&ok, c()), []);
    let wrong = doc(vec![pred(), para(), quiz(Some("a1")), sc("s1", "a3")]);
    assert_eq!(
        run(&wrong, c()),
        [("/blocks/4/skill".to_owned(), "socratic_structure")]
    );
    let two = doc(vec![
        pred(),
        para(),
        quiz(Some("a1")),
        sc("s1", "a2"),
        sc("s2", "a2"),
    ]);
    assert_eq!(
        run(&two, c()),
        [("/blocks/5".to_owned(), "socratic_structure")]
    );
    // The backend chose no skill: a surprise check is not allowed.
    let c = ctx(SocraticLessonKind::Lesson, true);
    assert_eq!(
        run(&ok, c),
        [("/blocks/4/skill".to_owned(), "socratic_structure")]
    );
}

fn diag(id: &str, skill: &str, d: &str) -> Value {
    oa(id, Some(skill), "diagnostic", Some(d))
}

fn diag_ctx() -> SocraticContext {
    ctx(SocraticLessonKind::Diagnostic(key("main_b")), true)
}

#[test]
fn diagnostic_has_one_medium_and_one_hard_per_skill() {
    let ok = doc(vec![
        diag("d1", "b1", "medium"),
        diag("d2", "b1", "hard"),
        diag("d3", "b2", "medium"),
        diag("d4", "b2", "hard"),
    ]);
    assert_eq!(run(&ok, diag_ctx()), []);

    let missing = doc(vec![
        diag("d1", "b1", "medium"),
        diag("d3", "b2", "medium"),
        diag("d4", "b2", "hard"),
    ]);
    assert_eq!(
        run(&missing, diag_ctx()),
        [("/blocks".to_owned(), "socratic_structure")]
    );

    let easy = doc(vec![
        diag("d1", "b1", "medium"),
        diag("d2", "b1", "hard"),
        diag("d3", "b2", "medium"),
        diag("d4", "b2", "hard"),
        diag("d5", "b2", "easy"),
    ]);
    assert_eq!(
        run(&easy, diag_ctx()),
        [("/blocks/5/difficulty".to_owned(), "socratic_structure")]
    );

    let repeated = doc(vec![
        diag("d1", "b1", "medium"),
        diag("d1b", "b1", "medium"),
        diag("d2", "b1", "hard"),
        diag("d3", "b2", "medium"),
        diag("d4", "b2", "hard"),
    ]);
    assert_eq!(
        run(&repeated, diag_ctx()),
        [("/blocks/2/difficulty".to_owned(), "socratic_structure")]
    );
}

#[test]
fn diagnostic_allows_only_diagnostic_open_answers() {
    let mut blocks = vec![
        diag("d1", "b1", "medium"),
        diag("d2", "b1", "hard"),
        diag("d3", "b2", "medium"),
        diag("d4", "b2", "hard"),
    ];
    blocks.push(quiz(Some("b1")));
    assert_eq!(
        run(&doc(blocks.clone()), diag_ctx()),
        [("/blocks/5".to_owned(), "socratic_structure")]
    );
    blocks.pop();
    blocks.push(oa("pr", Some("b1"), "practice", None));
    assert_eq!(
        run(&doc(blocks), diag_ctx()),
        [("/blocks/5".to_owned(), "socratic_structure")]
    );
}

#[test]
fn diagnostic_with_more_than_six_skills_asks_medium_only_for_the_last() {
    let skills = ["s1", "s2", "s3", "s4", "s5", "s6", "s7"];
    let c = || {
        SocraticContext::new(
            vec![branch("main", &skills)],
            SocraticLessonKind::Diagnostic(key("main")),
            true,
        )
    };
    let mut blocks = Vec::new();
    for (i, s) in skills.iter().enumerate() {
        blocks.push(diag(&format!("m{i}"), s, "medium"));
        if i < 5 {
            blocks.push(diag(&format!("hd{i}"), s, "hard"));
        }
    }
    assert_eq!(blocks.len(), 12);
    assert_eq!(run(&doc(blocks.clone()), c()), []);
    // A hard question for s6 (index 5) is over the 12-question cap.
    blocks.push(diag("hd5", "s6", "hard"));
    assert_eq!(
        run(&doc(blocks), c()),
        [("/blocks/13/difficulty".to_owned(), "socratic_structure")]
    );
}

fn assess(id: &str, skill: &str) -> Value {
    oa(id, Some(skill), "assessment", None)
}

#[test]
fn branch_assessment_covers_every_skill_of_the_branch_once() {
    let c = || ctx(SocraticLessonKind::BranchAssessment(key("main_b")), true);
    let ok = doc(vec![assess("a", "b1"), assess("b", "b2")]);
    assert_eq!(run(&ok, c()), []);
    let missing = doc(vec![assess("a", "b1")]);
    assert_eq!(
        run(&missing, c()),
        [("/blocks".to_owned(), "socratic_structure")]
    );
    let dup = doc(vec![
        assess("a", "b1"),
        assess("b", "b2"),
        assess("c", "b2"),
    ]);
    assert_eq!(
        run(&dup, c()),
        [("/blocks/3/skill".to_owned(), "socratic_structure")]
    );
    let other_branch = doc(vec![assess("a", "b1"), assess("b", "a1")]);
    let found = run(&other_branch, c());
    assert!(
        found.contains(&("/blocks/2/skill".to_owned(), "unknown_skill")),
        "{found:?}"
    );
    assert!(
        found.contains(&("/blocks".to_owned(), "socratic_structure")),
        "{found:?}"
    );
}

fn integrated(skill: Option<&str>) -> Value {
    oa("int", skill, "integrated", None)
}

#[test]
fn final_assessment_has_one_per_branch_and_one_integrated_without_skill() {
    let c = || ctx(SocraticLessonKind::FinalAssessment, true);
    let ok = doc(vec![assess("a", "a2"), assess("b", "b1"), integrated(None)]);
    assert_eq!(run(&ok, c()), []);

    let missing_branch = doc(vec![assess("a", "a2"), integrated(None)]);
    assert_eq!(
        run(&missing_branch, c()),
        [("/blocks".to_owned(), "socratic_structure")]
    );

    let same_branch = doc(vec![assess("a", "a2"), assess("b", "a3"), integrated(None)]);
    let found = run(&same_branch, c());
    assert!(
        found.contains(&("/blocks/2/skill".to_owned(), "socratic_structure")),
        "{found:?}"
    );

    let no_integrated = doc(vec![assess("a", "a2"), assess("b", "b1")]);
    assert_eq!(
        run(&no_integrated, c()),
        [("/blocks".to_owned(), "socratic_structure")]
    );

    let with_skill = doc(vec![
        assess("a", "a2"),
        assess("b", "b1"),
        integrated(Some("a1")),
    ]);
    assert_eq!(
        run(&with_skill, c()),
        [("/blocks/3/skill".to_owned(), "socratic_structure")]
    );
}

#[test]
fn unknown_branch_is_an_issue_not_a_skip() {
    for kind in [
        SocraticLessonKind::Diagnostic(key("nope")),
        SocraticLessonKind::BranchAssessment(key("nope")),
    ] {
        let d = doc(vec![assess("a", "b1")]);
        let found = run(&d, ctx(kind, true));
        assert!(
            found.contains(&("/blocks".to_owned(), "socratic_structure")),
            "{found:?}"
        );
    }
}

#[test]
fn diagnostic_with_more_than_twelve_skills_does_not_underflow() {
    let skills: Vec<String> = (0..14).map(|i| format!("s{i}")).collect();
    let refs: Vec<&str> = skills.iter().map(String::as_str).collect();
    let c = SocraticContext::new(
        vec![branch("main", &refs)],
        SocraticLessonKind::Diagnostic(key("main")),
        true,
    );
    // Every skill gets only the medium question.
    let blocks: Vec<Value> = skills
        .iter()
        .enumerate()
        .map(|(i, s)| diag(&format!("m{i}"), s, "medium"))
        .collect();
    assert_eq!(run(&doc(blocks), c), []);
}

#[test]
fn final_assessment_checks_the_weakest_skill_when_given() {
    let c = || {
        ctx(SocraticLessonKind::FinalAssessment, true).with_weakest_skill(key("main_a"), key("a3"))
    };
    let ok = doc(vec![assess("a", "a3"), assess("b", "b1"), integrated(None)]);
    assert_eq!(run(&ok, c()), []);
    let wrong = doc(vec![assess("a", "a2"), assess("b", "b1"), integrated(None)]);
    assert_eq!(
        run(&wrong, c()),
        [("/blocks/1/skill".to_owned(), "socratic_structure")]
    );
}

#[test]
fn other_exercises_are_allowed_in_assessments() {
    let extra = quiz(Some("b1"));
    let d = doc(vec![assess("a", "b1"), assess("b", "b2"), extra.clone()]);
    let c = ctx(SocraticLessonKind::BranchAssessment(key("main_b")), true);
    assert_eq!(run(&d, c), []);
    let d = doc(vec![
        assess("a", "a2"),
        assess("b", "b1"),
        integrated(None),
        extra,
    ]);
    assert_eq!(run(&d, ctx(SocraticLessonKind::FinalAssessment, true)), []);
}
#[test]
fn single_question_position_follows_the_cap_of_twelve() {
    // n <= 6: every skill gets two questions.
    assert_eq!(diagnostic_single_question_from(0), 0);
    assert_eq!(diagnostic_single_question_from(6), 6);
    // n > 6: the last 2n - 12 get one.
    assert_eq!(diagnostic_single_question_from(7), 5);
    assert_eq!(diagnostic_single_question_from(10), 2);
    // Saturates: all of them from 12 skills up.
    assert_eq!(diagnostic_single_question_from(12), 0);
    assert_eq!(diagnostic_single_question_from(20), 0);
}
