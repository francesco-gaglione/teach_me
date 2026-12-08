//! The exam tools over the slots of a chat assessment (`chat.md` §6.2-§6.3):
//! `branch`, `final_skill` and `integrated` are handed out, answered and
//! graded in the Grader mode of their kind. In-memory repositories and a fake
//! Grader model.

use domain::{
    AssessmentKind, OpenedFrom, Probe, Slot, SlotId, SlotKind, SlotPlan, SlotStatus, SlotVerdict,
    TutorSession, TutorSessionId, TutorSessionRepository,
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::exam_tools::{ExamOutcome, ExamTools};
use crate::exam_tools_tests::{Env, NOW, SECOND, USER, done, env, grade, key, topic_id};
use crate::fakes::Step;

/// The Grader's reply in `integrated` mode, with the points it found met.
fn integrated_grade(verdict: &str, met: &[usize]) -> Vec<Step> {
    let text = json!({"verdict": verdict, "feedback": "Manca un punto.", "misconception": null,
        "follow_up": null, "explained": false, "points_met": met})
    .to_string();
    vec![Step::Delta(Box::leak(text.into_boxed_str()))]
}

fn plan(kind: SlotKind) -> SlotPlan {
    let integrated = kind == SlotKind::Integrated;
    SlotPlan {
        kind,
        skill_key: (!integrated).then(|| key("s0")),
        difficulty: None,
        probe: Probe::Standard,
        prepared_text: integrated.then(|| "Fix the loop that edits the list.".to_owned()),
        rubric: (!integrated).then(|| "Explains why the value moves.".to_owned()),
        rubric_points: if integrated {
            vec!["Finds the bug".to_owned(), "Delivers a fix".to_owned()]
        } else {
            Vec::new()
        },
    }
}

/// An active assessment session with one open slot of `kind` at `position`.
async fn assessment(e: &Env, kind: SlotKind) -> TutorSession {
    let (assessment_kind, branch) = match kind {
        SlotKind::Branch => (AssessmentKind::Branch, Some(key("b0"))),
        _ => (AssessmentKind::Final, None),
    };
    let session = TutorSession::assessment(
        TutorSessionId::new(Uuid::from_u128(77)),
        topic_id(),
        assessment_kind,
        branch,
        OpenedFrom::NextStep,
        false,
        NOW,
    )
    .unwrap();
    e.repo.create_session(USER, &session).await.unwrap();
    add_slot(e, &session, kind, 0).await;
    session
}

async fn add_slot(e: &Env, session: &TutorSession, kind: SlotKind, position: u32) {
    let slot = Slot::new(
        SlotId::new(Uuid::from_u128(900 + u128::from(position))),
        session.id,
        position,
        plan(kind),
        NOW,
    )
    .unwrap();
    e.repo.create_slot(USER, &slot).await.unwrap();
}

async fn present(e: &Env, session: &TutorSession) -> Value {
    done(e.tools.next_question(&e.call(session, None)).await.unwrap())
}

/// Presents the open slot, then the person answers and the Tutor grades.
async fn answer_and_grade(e: &Env, session: &TutorSession) -> (Value, Value) {
    let first = present(e, session).await;
    e.advance(time::Duration::minutes(1));
    let answer = e.say(session, "Perché il valore si sposta.").await;
    let result = done(
        e.grade(session, answer, first["slot_id"].as_str().unwrap())
            .await
            .unwrap(),
    );
    (first, result)
}

fn slot_of(e: &Env, kind: SlotKind) -> Slot {
    e.repo
        .0
        .lock()
        .unwrap()
        .tutor_slots
        .iter()
        .map(|(_, s)| s.clone())
        .find(|s| s.plan.kind == kind)
        .unwrap()
}

#[tokio::test]
async fn a_branch_slot_is_presented_with_its_skill_and_graded_strict() {
    let e = env(vec![grade("correct")], SECOND).await;
    let session = assessment(&e, SlotKind::Branch).await;
    let (first, result) = answer_and_grade(&e, &session).await;

    assert_eq!(first["kind"], "branch");
    assert_eq!(first["skill"]["key"], "s0");
    assert!(first["prepared_text"].is_null());
    assert_eq!(first["done"], false);
    assert_eq!(
        result,
        json!({"verdict": "correct", "reveal": true, "follow_up_allowed": false,
               "feedback": "Manca il perché."})
    );
    let requests = e.requests();
    let context = &requests[0].system.last().unwrap().text;
    assert!(context.contains("Modalità: strict"), "{context}");
    assert!(
        context.contains("Explains why the value moves."),
        "{context}"
    );
    assert_eq!(slot_of(&e, SlotKind::Branch).status, SlotStatus::Graded);
}

#[tokio::test]
async fn a_final_skill_slot_is_graded_strict_and_a_wrong_answer_shows_feedback() {
    let e = env(vec![grade("incorrect")], SECOND).await;
    let session = assessment(&e, SlotKind::FinalSkill).await;
    let (first, result) = answer_and_grade(&e, &session).await;

    assert_eq!(first["kind"], "final_skill");
    assert_eq!(first["skill"]["key"], "s0");
    assert_eq!(result["verdict"], "incorrect");
    assert_eq!(result["reveal"], true);
    assert_eq!(result["follow_up_allowed"], false);
    assert_eq!(result["feedback"], "Manca il perché.");
    let slot = slot_of(&e, SlotKind::FinalSkill);
    assert_eq!(slot.status, SlotStatus::Graded);
    assert_eq!(slot.verdict, Some(SlotVerdict::Incorrect));
    let requests = e.requests();
    let context = &requests[0].system.last().unwrap().text;
    assert!(context.contains("Modalità: strict"), "{context}");
}

#[tokio::test]
async fn the_integrated_slot_is_presented_with_its_text_and_no_skill() {
    let e = env(vec![integrated_grade("correct", &[0, 1])], SECOND).await;
    let session = assessment(&e, SlotKind::Integrated).await;
    let (first, result) = answer_and_grade(&e, &session).await;

    assert_eq!(first["kind"], "integrated");
    assert!(first["skill"].is_null());
    assert_eq!(first["prepared_text"], "Fix the loop that edits the list.");
    assert_eq!(result["verdict"], "correct");
    assert_eq!(result["reveal"], true);
    let requests = e.requests();
    let context = &requests[0].system.last().unwrap().text;
    assert!(context.contains("Modalità: integrated"), "{context}");
    assert!(context.contains("0. Finds the bug"), "{context}");
    assert!(context.contains("1. Delivers a fix"), "{context}");
    let slot = slot_of(&e, SlotKind::Integrated);
    assert_eq!(slot.status, SlotStatus::Graded);
    assert_eq!(slot.verdict, Some(SlotVerdict::Correct));
    assert_eq!(e.evidence_count(), 0, "the integrated problem has no skill");
}

#[tokio::test]
async fn the_integrated_slot_with_a_point_missing_is_not_correct() {
    let e = env(vec![integrated_grade("partial", &[0])], SECOND).await;
    let session = assessment(&e, SlotKind::Integrated).await;
    let (_first, result) = answer_and_grade(&e, &session).await;
    assert_eq!(result["verdict"], "partial");
    assert_eq!(result["feedback"], "Manca un punto.");
    assert_eq!(
        slot_of(&e, SlotKind::Integrated).verdict,
        Some(SlotVerdict::Partial)
    );
}

#[tokio::test]
async fn a_correct_verdict_with_a_rubric_point_missing_is_not_accepted() {
    // The Grader decides per point: a "correct" that leaves a point out is
    // unusable, so the slot stays pending instead of passing.
    let e = env(vec![integrated_grade("correct", &[1])], SECOND).await;
    let session = assessment(&e, SlotKind::Integrated).await;
    let (_first, result) = answer_and_grade(&e, &session).await;
    assert_eq!(result["verdict"], "pending");
    assert_eq!(
        slot_of(&e, SlotKind::Integrated).status,
        SlotStatus::Pending
    );
}

#[tokio::test]
async fn a_slot_of_the_wrong_assessment_is_not_graded() {
    let e = env(vec![], SECOND).await;
    // A final-skill slot inside a branch session: a defect, answered as such.
    let session = assessment(&e, SlotKind::Branch).await;
    {
        let mut s = e.repo.0.lock().unwrap();
        s.tutor_slots[0].1.plan.kind = SlotKind::FinalSkill;
    }
    let first = present(&e, &session).await;
    e.advance(time::Duration::minutes(1));
    let answer = e.say(&session, "Una risposta.").await;
    let outcome = e
        .grade(&session, answer, first["slot_id"].as_str().unwrap())
        .await
        .unwrap();
    assert!(matches!(outcome, ExamOutcome::Refused(_)));
    assert_eq!(e.requests().len(), 0);
}

// ---- the plan and the lazy slots (`chat.md` §6.2) ----

/// Two branches: `main` with s0 (level 3) and s1 (level 1), `b1` with s2 and
/// s3 (both level 2). The weakest skills are s1 and s2 (the first of a tie).
fn two_branches(e: &Env) {
    let mut s = e.repo.0.lock().unwrap();
    let main = &mut s.skill_trees[0].1[0];
    main.skills.truncate(2);
    main.skills[0].level = domain::SkillLevel::new(3).unwrap();
    main.skills[1].level = domain::SkillLevel::new(1).unwrap();
    let mut second = main.clone();
    second.key = key("b1");
    second.position = 1;
    second.skills = vec![
        domain::Skill {
            key: key("s2"),
            position: 0,
            level: domain::SkillLevel::new(2).unwrap(),
            ..main.skills[0].clone()
        },
        domain::Skill {
            key: key("s3"),
            position: 1,
            level: domain::SkillLevel::new(2).unwrap(),
            ..main.skills[1].clone()
        },
    ];
    for skill in &mut second.skills {
        skill.branch_key = key("b1");
    }
    s.skill_trees[0].1.push(second);
}

fn stored_slots(e: &Env) -> usize {
    e.repo.0.lock().unwrap().tutor_slots.len()
}

#[tokio::test]
async fn a_branch_assessment_asks_each_active_skill_in_position_order() {
    let e = env(vec![grade("correct"), grade("correct")], SECOND).await;
    {
        let mut s = e.repo.0.lock().unwrap();
        for skill in &mut s.skill_trees[0].1[0].skills[2..] {
            skill.status = domain::SkillStatus::Retired;
        }
    }
    let session = e
        .sessions
        .start_branch_assessment(USER, topic_id(), key("main"))
        .await
        .unwrap();
    assert_eq!(session.status, domain::TutorSessionStatus::Active);
    assert_eq!(session.plan, vec![key("s0"), key("s1")]);
    assert_eq!(e.repo.0.lock().unwrap().jobs.len(), 0, "no preparation job");
    assert_eq!(stored_slots(&e), 0, "no slot before its call");

    let (first, _) = answer_and_grade(&e, &session).await;
    assert_eq!(first["kind"], "branch");
    assert_eq!(first["skill"]["key"], "s0");
    assert_eq!(first["remaining"], 1);
    assert_eq!(stored_slots(&e), 1, "one slot per call");
    let (second, _) = answer_and_grade(&e, &session).await;
    assert_eq!(second["skill"]["key"], "s1");
    assert_eq!(second["remaining"], 0);
    let end = present(&e, &session).await;
    assert_eq!(end["done"], true);
    assert_eq!(stored_slots(&e), 2);
}

#[tokio::test]
async fn a_branch_assessment_of_an_unknown_or_empty_branch_writes_nothing() {
    let e = env(vec![], SECOND).await;
    let err = e
        .sessions
        .start_branch_assessment(USER, topic_id(), key("nope"))
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        crate::AppError::Conflict(crate::ConflictReason::NoActiveSkills)
    ));
    assert_eq!(e.repo.0.lock().unwrap().tutor_sessions.len(), 0);
}

#[tokio::test]
async fn a_final_assessment_asks_the_weakest_skill_of_each_branch_then_the_integrated_problem() {
    let e = env(vec![grade("correct"), grade("correct")], SECOND).await;
    two_branches(&e);
    let session = e
        .sessions
        .start_final_assessment(USER, topic_id())
        .await
        .unwrap();
    assert_eq!(session.plan, vec![key("s1"), key("s2")]);
    // The job succeeds: the problem is stored, not turned into a slot.
    let problem = domain::IntegratedProblem {
        text: "Fix the loop that edits the list.".to_owned(),
        points: vec!["Finds the bug".to_owned(), "Delivers a fix".to_owned()],
    };
    e.sessions
        .finish_preparation(USER, topic_id(), &problem)
        .await
        .unwrap();
    let session = e.session(session.id);
    assert_eq!(session.status, domain::TutorSessionStatus::Active);
    assert_eq!(stored_slots(&e), 0);
    // The plan is fixed at the start: a level that moves later changes nothing.
    e.repo.0.lock().unwrap().skill_trees[0].1[0].skills[0].level =
        domain::SkillLevel::new(0).unwrap();

    let (first, _) = answer_and_grade(&e, &session).await;
    assert_eq!(
        (first["kind"].as_str(), first["skill"]["key"].as_str()),
        (Some("final_skill"), Some("s1"))
    );
    assert_eq!(first["remaining"], 2);
    let (second, _) = answer_and_grade(&e, &session).await;
    assert_eq!(second["skill"]["key"], "s2");
    assert_eq!(second["remaining"], 1);
    assert_eq!(
        stored_slots(&e),
        2,
        "the integrated slot waits for its turn"
    );

    let last = present(&e, &session).await;
    assert_eq!(last["kind"], "integrated");
    assert!(last["skill"].is_null());
    assert_eq!(last["prepared_text"], "Fix the loop that edits the list.");
    assert_eq!(last["remaining"], 0);
    let slot = slot_of(&e, SlotKind::Integrated);
    assert_eq!(slot.plan.rubric_points, problem.points);
    assert_eq!(slot.position, 2);
    assert_eq!(stored_slots(&e), 3);
}

#[tokio::test]
async fn a_final_assessment_with_no_active_skill_writes_nothing() {
    let e = env(vec![], SECOND).await;
    for skill in &mut e.repo.0.lock().unwrap().skill_trees[0].1[0].skills {
        skill.status = domain::SkillStatus::Retired;
    }
    let err = e
        .sessions
        .start_final_assessment(USER, topic_id())
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        crate::AppError::Conflict(crate::ConflictReason::NoActiveSkills)
    ));
    assert_eq!(e.repo.0.lock().unwrap().tutor_sessions.len(), 0);
}

// ---- finish, result and regrade (`chat.md` §6.1, §6.5) ----

use std::time::Duration;

use domain::{BranchStatus, SessionResult, TutorSessionStatus};

use crate::exam_tools_tests::late;
use crate::tutor_grading_tests::{grading_jobs, runner};

const SLOW: Duration = Duration::from_millis(50);

/// A branch assessment on `main` limited to its first `n` skills.
async fn branch_session(e: &Env, n: usize) -> TutorSession {
    for skill in &mut e.repo.0.lock().unwrap().skill_trees[0].1[0].skills[n..] {
        skill.status = domain::SkillStatus::Retired;
    }
    e.sessions
        .start_branch_assessment(USER, topic_id(), key("main"))
        .await
        .unwrap()
}

/// A final assessment, active, with its integrated problem stored. Its plan is
/// the weakest skill of the single branch: `s0`.
async fn final_session(e: &Env) -> TutorSession {
    let session = e
        .sessions
        .start_final_assessment(USER, topic_id())
        .await
        .unwrap();
    let problem = domain::IntegratedProblem {
        text: "Fix the loop that edits the list.".to_owned(),
        points: vec!["Finds the bug".to_owned(), "Delivers a fix".to_owned()],
    };
    e.sessions
        .finish_preparation(USER, topic_id(), &problem)
        .await
        .unwrap();
    e.session(session.id)
}

fn result_of(e: &Env, session: &TutorSession) -> SessionResult {
    e.session(session.id)
        .result
        .expect("the session has a result")
}

fn branch_status(e: &Env) -> BranchStatus {
    e.repo.0.lock().unwrap().skill_trees[0].1[0].status
}

#[tokio::test]
async fn an_all_correct_branch_assessment_finishes_passed_and_marks_the_branch() {
    let e = env(vec![grade("correct"), grade("correct")], SLOW).await;
    let session = branch_session(&e, 2).await;
    answer_and_grade(&e, &session).await;
    answer_and_grade(&e, &session).await;
    assert!(
        e.session(session.id).is_open(),
        "the plan is not exhausted yet"
    );

    let end = present(&e, &session).await;
    assert_eq!(end["done"], true);
    assert_eq!(
        end["summary"],
        json!({"graded": 2, "pending": 0, "passed": true, "skills_to_review": []})
    );
    let stored = e.session(session.id);
    assert_eq!(stored.status, TutorSessionStatus::Finished);
    assert_eq!(stored.finished_at, Some(*e.clock.0.lock().unwrap()));
    let result = stored.result.unwrap();
    assert_eq!(result.passed, Some(true));
    assert_eq!(result.pending_count, 0);
    assert_eq!(branch_status(&e), BranchStatus::Passed);
    // A passed assessment starts no cooldown and a repeated call changes nothing.
    let sessions = e.repo.finished_assessments(USER, topic_id()).await.unwrap();
    assert_eq!(domain::failed_chat_assessments(&sessions).len(), 0);
    let again = e
        .tools
        .next_question(&e.call(&session, None))
        .await
        .unwrap();
    assert!(
        matches!(again, ExamOutcome::Refused(_)),
        "a finished session serves no question"
    );
    assert_eq!(e.session(session.id).result.unwrap().passed, Some(true));
}

#[tokio::test]
async fn a_wrong_answer_demotes_the_skill_and_fails_the_branch_with_a_cooldown() {
    let e = env(vec![grade("incorrect")], SLOW).await;
    let session = branch_session(&e, 1).await;
    answer_and_grade(&e, &session).await;
    // The demotion happens at grading time, before the session ends.
    assert_eq!(e.level_of("s0"), 2);
    assert_eq!(e.evidence_count(), 1);
    present(&e, &session).await;

    let stored = e.session(session.id);
    let result = stored.result.clone().unwrap();
    assert_eq!(result.passed, Some(false));
    assert_eq!(result.pending_count, 0);
    assert_eq!(
        result.level_changes,
        vec![domain::LevelChange {
            skill_key: key("s0"),
            from: domain::SkillLevel::new(3).unwrap(),
            to: domain::SkillLevel::new(2).unwrap(),
        }]
    );
    assert_ne!(branch_status(&e), BranchStatus::Passed);
    // The cooldown reader sees the chat assessment, from `finished_at`.
    let sessions = e.repo.finished_assessments(USER, topic_id()).await.unwrap();
    let failed = domain::failed_chat_assessments(&sessions);
    assert_eq!(failed.len(), 1);
    assert_eq!(
        failed[0].scope,
        domain::AssessmentScope::Branch(key("main"))
    );
    assert_eq!(Some(failed[0].ended_at), stored.finished_at);
    let steps = crate::NextStepService::new(
        e.repo.clone(),
        e.repo.clone(),
        std::sync::Arc::new(crate::review_tests::FakeReviews::default()),
        e.repo.clone(),
        e.repo.clone(),
        e.clock.clone(),
    )
    .with_chat_assessments(e.repo.clone());
    assert_eq!(
        steps.failed_assessments(USER, topic_id()).await.unwrap(),
        failed
    );
}

#[tokio::test]
async fn a_pending_slot_leaves_the_result_open_until_the_job_grades_it() {
    let e = env(vec![late(), late(), grade("correct")], SLOW).await;
    let session = branch_session(&e, 1).await;
    let (_, verdict) = answer_and_grade(&e, &session).await;
    assert_eq!(verdict["verdict"], "pending");

    let end = present(&e, &session).await;
    assert_eq!(end["done"], true);
    let result = result_of(&e, &session);
    assert_eq!(
        result.passed, None,
        "a slow Grader does not fail the learner"
    );
    assert_eq!(result.pending_count, 1);
    assert_eq!(grading_jobs(&e).len(), 1, "the pending slot queues the job");

    assert!(runner(&e).run_next().await.unwrap());
    let result = result_of(&e, &session);
    assert_eq!(result.passed, Some(true));
    assert_eq!(result.pending_count, 0);
    assert_eq!(branch_status(&e), BranchStatus::Passed);
    let updated = e
        .events
        .snapshot()
        .iter()
        .filter(|ev| {
            matches!(&ev.payload, domain::TopicEventPayload::SessionUpdated(s)
            if s.id == session.id && s.result.as_ref().is_some_and(|r| r.passed == Some(true)))
        })
        .count();
    assert_eq!(updated, 1, "session_updated carries the settled result");
}

#[tokio::test]
async fn a_failed_slot_fails_the_summary_even_with_another_still_pending() {
    let e = env(vec![grade("incorrect"), late(), late()], SLOW).await;
    let session = branch_session(&e, 2).await;
    answer_and_grade(&e, &session).await;
    answer_and_grade(&e, &session).await;

    let end = present(&e, &session).await;
    assert_eq!(
        end["summary"],
        json!({"graded": 1, "pending": 1, "passed": false, "skills_to_review": ["s0"]})
    );
    let result = result_of(&e, &session);
    assert_eq!((result.passed, result.pending_count), (Some(false), 1));
}

#[tokio::test]
async fn a_pending_slot_graded_wrong_later_fails_the_assessment_from_its_finish() {
    let e = env(vec![late(), late(), grade("incorrect")], SLOW).await;
    let session = branch_session(&e, 1).await;
    answer_and_grade(&e, &session).await;
    present(&e, &session).await;
    let finished_at = e.session(session.id).finished_at;
    e.advance(time::Duration::hours(2));

    assert!(runner(&e).run_next().await.unwrap());
    let stored = e.session(session.id);
    // The cooldown reader counts it from `finished_at` too, not from the grading.
    let sessions = e.repo.finished_assessments(USER, topic_id()).await.unwrap();
    let failed = domain::failed_chat_assessments(&sessions);
    assert_eq!(failed.len(), 1);
    assert_eq!(Some(failed[0].ended_at), finished_at);
    assert_eq!(stored.result.as_ref().unwrap().passed, Some(false));
    assert_eq!(
        stored.finished_at, finished_at,
        "the cooldown counts from the finish"
    );
    assert_eq!(e.level_of("s0"), 2);
    let changes = stored.result.unwrap().level_changes;
    assert_eq!(changes.len(), 1);
}

#[tokio::test]
async fn a_slot_the_grader_never_answers_is_neither_passed_nor_failed() {
    let bad = || vec![crate::fakes::Step::Delta("not json")];
    let e = env(vec![late(), late(), bad(), bad(), bad()], SLOW).await;
    let session = branch_session(&e, 1).await;
    answer_and_grade(&e, &session).await;
    present(&e, &session).await;
    assert!(runner(&e).run_next().await.unwrap());

    assert_eq!(slot_of(&e, SlotKind::Branch).status, SlotStatus::Void);
    let result = result_of(&e, &session);
    assert_eq!((result.passed, result.pending_count), (None, 0));
    let sessions = e.repo.finished_assessments(USER, topic_id()).await.unwrap();
    assert_eq!(domain::failed_chat_assessments(&sessions).len(), 0);
    assert_ne!(branch_status(&e), BranchStatus::Passed);
}

#[tokio::test]
async fn an_unanswered_integrated_slot_fails_the_final_assessment_with_no_evidence() {
    let e = env(vec![grade("correct")], SLOW).await;
    let session = final_session(&e).await;
    answer_and_grade(&e, &session).await;
    let last = present(&e, &session).await;
    assert_eq!(last["kind"], "integrated");
    let evidence = e.evidence_count();

    // The learner never answers it: the session ends with the slot open.
    e.advance(time::Duration::minutes(5));
    e.sessions
        .finish_assessment(USER, session.id)
        .await
        .unwrap();

    let stored = e.session(session.id);
    assert_eq!(stored.status, TutorSessionStatus::Finished);
    let result = stored.result.clone().unwrap();
    assert_eq!((result.passed, result.pending_count), (Some(false), 0));
    assert_eq!(
        e.evidence_count(),
        evidence,
        "no fail evidence for the unanswered slot"
    );
    let sessions = e.repo.finished_assessments(USER, topic_id()).await.unwrap();
    let failed = domain::failed_chat_assessments(&sessions);
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].scope, domain::AssessmentScope::Final);
    assert_eq!(Some(failed[0].ended_at), stored.finished_at);
    assert!(!domain::final_chat_assessment_passed(&sessions));
}

#[tokio::test]
async fn a_pending_integrated_slot_is_regraded_from_its_stored_points() {
    let e = env(
        // `next_question` retries the pending slot before it ends the session.
        vec![
            grade("correct"),
            late(),
            late(),
            integrated_grade("correct", &[0, 1]),
        ],
        SLOW,
    )
    .await;
    let session = final_session(&e).await;
    answer_and_grade(&e, &session).await;
    let (_, verdict) = answer_and_grade(&e, &session).await;
    assert_eq!(verdict["verdict"], "pending");
    assert_eq!(present(&e, &session).await["done"], true);
    let result = result_of(&e, &session);
    assert_eq!((result.passed, result.pending_count), (None, 1));
    assert_eq!(
        grading_jobs(&e).len(),
        1,
        "an integrated slot queues the job too"
    );

    assert!(runner(&e).run_next().await.unwrap());
    let slot = slot_of(&e, SlotKind::Integrated);
    assert_eq!(slot.status, SlotStatus::Graded);
    let requests = e.requests();
    let context = &requests.last().unwrap().system.last().unwrap().text;
    assert!(context.contains("Modalità: integrated"), "{context}");
    assert!(context.contains("1. Delivers a fix"), "{context}");
    let result = result_of(&e, &session);
    assert_eq!((result.passed, result.pending_count), (Some(true), 0));
    let sessions = e.repo.finished_assessments(USER, topic_id()).await.unwrap();
    assert!(domain::final_chat_assessment_passed(&sessions));
}

#[tokio::test]
async fn an_integrated_answer_missing_a_point_fails_the_final_assessment() {
    let e = env(
        vec![grade("correct"), integrated_grade("partial", &[0])],
        SLOW,
    )
    .await;
    let session = final_session(&e).await;
    answer_and_grade(&e, &session).await;
    answer_and_grade(&e, &session).await;
    present(&e, &session).await;
    assert_eq!(result_of(&e, &session).passed, Some(false));
}

#[tokio::test]
async fn the_final_summary_names_the_failed_skill_to_review() {
    let e = env(
        vec![grade("incorrect"), integrated_grade("correct", &[0, 1])],
        SLOW,
    )
    .await;
    let session = final_session(&e).await;
    answer_and_grade(&e, &session).await;
    answer_and_grade(&e, &session).await;
    let end = present(&e, &session).await;
    assert_eq!(end["done"], true);
    assert_eq!(
        end["summary"],
        json!({"graded": 2, "pending": 0, "passed": false, "skills_to_review": ["s0"]})
    );
}
