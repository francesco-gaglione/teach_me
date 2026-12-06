//! The diagnostic in chat through the exam tools (`chat.md` §6.3-§6.5,
//! `skills.md` §7.4): the plan of slots, the evidence, the placement at the
//! end and the hook of a slot graded late. Same fixture as the surprise tests.

use std::sync::Arc;
use std::time::Duration;

use domain::{
    BranchStatus, EvidenceSource, Skill, SkillStatus, SlotStatus, TutorSession, TutorSessionStatus,
};
use serde_json::{Value, json};
use time::Duration as Span;

use crate::exam_tools::{ExamOutcome, ExamRefusal, ExamTools};
use crate::exam_tools_tests::{
    Env, NOW, SECOND, USER, done, env, gate_then, grade, key, late, topic_id,
};
use crate::fakes::Step;
use domain::TutorSessionRepository;

/// The fixture has four skills at level 3: keep the first `n`, at level 0.
fn fresh(e: &Env, n: usize) {
    let mut s = e.repo.0.lock().unwrap();
    for b in &mut s.skill_trees[0].1 {
        for (i, skill) in b.skills.iter_mut().enumerate() {
            skill.level = domain::SkillLevel::ZERO;
            skill.peak_level = domain::SkillLevel::ZERO;
            if i >= n {
                skill.status = SkillStatus::Retired;
            }
        }
    }
}

/// A reply the Grader cannot use: it fails at once.
fn bad() -> Vec<Step> {
    vec![Step::Delta("not json")]
}

fn skill(e: &Env, k: &str) -> Skill {
    let s = e.repo.0.lock().unwrap();
    s.skill_trees[0]
        .1
        .iter()
        .flat_map(|b| b.skills.iter())
        .find(|x| x.key.as_str() == k)
        .unwrap()
        .clone()
}

fn branch_status(e: &Env) -> BranchStatus {
    e.repo.0.lock().unwrap().skill_trees[0].1[0].status
}

fn diagnostic_evidence(e: &Env) -> Vec<domain::EvidenceRecord> {
    e.repo
        .0
        .lock()
        .unwrap()
        .evidence
        .iter()
        .map(|(_, r)| r.clone())
        .filter(|r| r.evidence.source == EvidenceSource::Diagnostic)
        .collect()
}

impl Env {
    async fn diagnostic(&self) -> TutorSession {
        self.sessions
            .start_diagnostic(USER, topic_id(), key("main"))
            .await
            .unwrap()
    }

    async fn next(&self, session: &TutorSession) -> Value {
        done(
            self.tools
                .next_question(&self.call(session, None))
                .await
                .unwrap(),
        )
    }

    /// The person answers the question just handed out, a minute later, and
    /// the Tutor grades it.
    async fn answer(&self, session: &TutorSession, question: &Value) -> Value {
        self.advance(Span::minutes(1));
        let message = self.say(session, "Una risposta.").await;
        done(
            self.grade(session, message, question["slot_id"].as_str().unwrap())
                .await
                .unwrap(),
        )
    }

    /// `next_question` then the answer, as two turns of the chat do.
    async fn ask_and_grade(&self, session: &TutorSession) -> (Value, Value) {
        let question = self.next(session).await;
        let result = self.answer(session, &question).await;
        (question, result)
    }
}

fn level_changes(session: &TutorSession) -> Vec<(String, u8, u8)> {
    session
        .result
        .as_ref()
        .unwrap()
        .level_changes
        .iter()
        .map(|c| (c.skill_key.to_string(), c.from.get(), c.to.get()))
        .collect()
}

#[tokio::test]
async fn a_full_diagnostic_adapts_places_each_skill_and_finishes_the_session() {
    let e = env(
        vec![
            grade("correct"),   // s0 medium
            grade("correct"),   // s0 hard
            grade("incorrect"), // s1 medium
            grade("partial"),   // s1 easy: partial counts as wrong
        ],
        SECOND,
    )
    .await;
    fresh(&e, 2);
    let session = e.diagnostic().await;
    let before = e.events.snapshot().len();

    let (q, r) = e.ask_and_grade(&session).await;
    assert_eq!(
        (q["kind"].as_str(), q["difficulty"].as_str()),
        (Some("diagnostic"), Some("medium"))
    );
    assert_eq!(q["skill"]["key"], "s0");
    assert_eq!(q["probe"], "standard");
    assert_eq!(q["prepared_text"], Value::Null);
    // medium, hard for s0 and medium, easy for s1: 3 after this one.
    assert_eq!(q["remaining"], 3);
    // The diagnosis reveals nothing (chat.md §6.3).
    assert_eq!(
        r,
        json!({"verdict": "correct", "reveal": false, "follow_up_allowed": false, "feedback": null})
    );
    // Evidence is recorded as the answers come, but no level moves yet.
    assert_eq!(diagnostic_evidence(&e).len(), 1);
    assert_eq!(e.level_of("s0"), 0);

    let (q, _) = e.ask_and_grade(&session).await;
    assert_eq!(
        (q["skill"]["key"].as_str(), q["difficulty"].as_str()),
        (Some("s0"), Some("hard"))
    );
    assert_eq!(q["remaining"], 2);
    let (q, r) = e.ask_and_grade(&session).await;
    assert_eq!(
        (q["skill"]["key"].as_str(), q["difficulty"].as_str()),
        (Some("s1"), Some("medium"))
    );
    assert_eq!(r["verdict"], "incorrect");
    let (q, _) = e.ask_and_grade(&session).await;
    assert_eq!(
        (q["skill"]["key"].as_str(), q["difficulty"].as_str()),
        (Some("s1"), Some("easy"))
    );
    assert_eq!(q["remaining"], 0);
    assert_eq!(e.level_of("s0"), 0);
    assert_eq!(branch_status(&e), BranchStatus::NotStarted);

    let end = e.next(&session).await;
    assert_eq!(end["done"], true);
    assert_eq!(end["slot_id"], Value::Null);
    assert_eq!(end["remaining"], 0);
    assert_eq!(
        end["summary"],
        json!({"levels": {"s0": 3, "s1": 0}, "under_evaluation": []})
    );

    let stored = e.session(session.id);
    assert_eq!(stored.status, TutorSessionStatus::Finished);
    let result = stored.result.clone().unwrap();
    assert_eq!((result.passed, result.pending_count), (None, 0));
    assert_eq!(level_changes(&stored), vec![("s0".to_owned(), 0, 3)]);
    assert_eq!((e.level_of("s0"), e.level_of("s1")), (3, 0));
    assert_eq!(skill(&e, "s0").peak_level.get(), 3);
    assert_eq!(branch_status(&e), BranchStatus::Learning);
    // The first check toward level 4 is the earliest passing answer, as read
    // from its stored row.
    let first_pass = diagnostic_evidence(&e)
        .into_iter()
        .filter(|r| r.skill_key.as_str() == "s0")
        .map(|r| r.evidence.created_at)
        .min()
        .unwrap();
    assert_eq!(skill(&e, "s0").level_changed_at, Some(first_pass));
    // s1 stayed at 0: nothing moved, nothing stamped.
    assert_eq!(skill(&e, "s1").level_changed_at, None);
    let events: Vec<_> = e.events.snapshot().into_iter().skip(before).collect();
    assert!(
        events.iter().any(|ev| matches!(&ev.payload,
            domain::TopicEventPayload::SessionUpdated(s)
                if s.id == session.id && s.status == TutorSessionStatus::Finished)),
        "{events:?}"
    );
    assert_eq!(diagnostic_evidence(&e).len(), 4);
}

#[tokio::test]
async fn a_wrong_medium_asks_easy_and_a_right_easy_places_at_one() {
    let e = env(vec![grade("incorrect"), grade("correct")], SECOND).await;
    fresh(&e, 1);
    let session = e.diagnostic().await;
    e.ask_and_grade(&session).await;
    let (q, _) = e.ask_and_grade(&session).await;
    assert_eq!(q["difficulty"], "easy");
    let end = e.next(&session).await;
    assert_eq!(end["summary"]["levels"], json!({"s0": 1}));
    assert_eq!(e.level_of("s0"), 1);
}

#[tokio::test]
async fn next_question_is_idempotent_while_the_slot_is_open() {
    let e = env(vec![], SECOND).await;
    fresh(&e, 2);
    let session = e.diagnostic().await;
    let first = e.next(&session).await;
    let again = e.next(&session).await;
    assert_eq!(first, again);
    assert_eq!(e.repo.0.lock().unwrap().tutor_slots.len(), 1);
    let slot = e.slot();
    assert!(slot.asked_at.is_some());
}

#[tokio::test]
async fn an_answer_graded_twice_records_one_evidence_and_returns_the_stored_verdict() {
    let e = env(vec![grade("correct")], SECOND).await;
    fresh(&e, 1);
    let session = e.diagnostic().await;
    let question = e.next(&session).await;
    e.advance(Span::minutes(1));
    let message = e.say(&session, "Una risposta.").await;
    let slot_id = question["slot_id"].as_str().unwrap();
    let first = done(e.grade(&session, message, slot_id).await.unwrap());
    // The turn is retried: same answer message, same slot.
    let again = done(e.grade(&session, message, slot_id).await.unwrap());
    assert_eq!(first, again);
    assert_eq!(first["feedback"], Value::Null);
    assert_eq!(diagnostic_evidence(&e).len(), 1);
    assert_eq!(e.requests().len(), 1, "graded once");
}

#[tokio::test]
async fn grading_a_slot_that_is_not_open_is_refused() {
    let e = env(vec![grade("correct")], SECOND).await;
    fresh(&e, 1);
    let session = e.diagnostic().await;
    // No question was handed out yet.
    let message = e.say(&session, "Una risposta.").await;
    let refused = e
        .grade(&session, message, "00000000-0000-0000-0000-0000000000aa")
        .await
        .unwrap();
    assert_eq!(refused, ExamOutcome::Refused(ExamRefusal::SlotNotOpen));
    // A message written before the question was asked is not its answer.
    let question = e.next(&session).await;
    e.advance(Span::minutes(1));
    let answer = e.say(&session, "Una risposta.").await;
    let slot_id = question["slot_id"].as_str().unwrap();
    done(e.grade(&session, answer, slot_id).await.unwrap());
    // The slot is graded now: a second answer to it finds it closed.
    e.advance(Span::minutes(1));
    let late_answer = e.say(&session, "Ancora.").await;
    let refused = e.grade(&session, late_answer, slot_id).await.unwrap();
    assert_eq!(refused, ExamOutcome::Refused(ExamRefusal::SlotNotOpen));
    assert_eq!(diagnostic_evidence(&e).len(), 1);
}

#[tokio::test]
async fn a_pending_medium_moves_on_and_the_skill_is_placed_when_graded_later() {
    let e = env(
        vec![
            // Every `next_question` retries the pending slot (§6.5) and so does
            // every `grade_answer`, after grading its own answer, on the same
            // budget as the call.
            late(),           // turn 1: s0 medium is late, so it is pending
            bad(),            // turn 2, next_question: the retry fails
            grade("correct"), // turn 2: s1 medium
            bad(),            // turn 2, grade_answer: the retry fails too
            bad(),            // turn 3, next_question: retry
            grade("correct"), // turn 3: s1 hard
            bad(),            // turn 3, grade_answer: retry
            bad(),            // the end of the plan: the last retry
            grade("correct"), // the grading job, later
        ],
        Duration::from_millis(50),
    )
    .await;
    fresh(&e, 2);
    let session = e.diagnostic().await;
    let (_, r) = e.ask_and_grade(&session).await;
    assert_eq!(r["verdict"], "pending");
    assert_eq!(diagnostic_evidence(&e).len(), 0);

    // The plan moves to the other skill while s0's medium waits.
    let (q, _) = e.ask_and_grade(&session).await;
    assert_eq!(q["skill"]["key"], "s1");
    let (q, _) = e.ask_and_grade(&session).await;
    assert_eq!(
        (q["skill"]["key"].as_str(), q["difficulty"].as_str()),
        (Some("s1"), Some("hard"))
    );

    // Over: s0 is still under evaluation, s1 is placed.
    let end = e.next(&session).await;
    assert_eq!(end["done"], true);
    assert_eq!(
        end["summary"],
        json!({"levels": {"s1": 3}, "under_evaluation": ["s0"]})
    );
    let stored = e.session(session.id);
    assert_eq!(stored.status, TutorSessionStatus::Finished);
    assert_eq!(stored.result.as_ref().unwrap().pending_count, 1);
    assert_eq!(level_changes(&stored), vec![("s1".to_owned(), 0, 3)]);
    assert_eq!(e.level_of("s0"), 0);

    // The grading job, later: the same function as the Tutor's turn.
    let events_before = e.events.snapshot().len();
    let topic = e.topic().await;
    let settled = e
        .grading
        .retry_pending(USER, &topic, session.id, None, e.grading.deadline())
        .await
        .unwrap();
    assert_eq!(settled.len(), 1);
    // Medium right and no follow-up: placed on the medium question alone.
    let stored = e.session(session.id);
    assert_eq!(stored.result.as_ref().unwrap().pending_count, 0);
    assert_eq!(
        level_changes(&stored),
        vec![("s1".to_owned(), 0, 3), ("s0".to_owned(), 0, 2)]
    );
    assert_eq!(e.level_of("s0"), 2);
    assert_eq!(diagnostic_evidence(&e).len(), 3);
    // Graded much later, dated by the answer: the first turn's message.
    let s0_evidence: Vec<_> = diagnostic_evidence(&e)
        .into_iter()
        .filter(|r| r.skill_key.as_str() == "s0")
        .collect();
    assert_eq!(s0_evidence.len(), 1);
    assert_eq!(s0_evidence[0].evidence.created_at, NOW + Span::minutes(1));
    let events: Vec<_> = e
        .events
        .snapshot()
        .into_iter()
        .skip(events_before)
        .collect();
    assert!(
        events.iter().any(|ev| matches!(&ev.payload,
            domain::TopicEventPayload::SessionUpdated(s)
                if s.id == session.id && s.result.as_ref().is_some_and(|r| r.pending_count == 0))),
        "{events:?}"
    );
    // Grading it again changes nothing.
    e.grading
        .retry_pending(USER, &topic, session.id, None, e.grading.deadline())
        .await
        .unwrap();
    assert_eq!(e.level_of("s0"), 2);
    assert_eq!(level_changes(&e.session(session.id)).len(), 2);
}

#[tokio::test]
async fn an_abandoned_diagnostic_keeps_its_evidence_and_places_nothing() {
    let e = env(vec![grade("correct")], SECOND).await;
    fresh(&e, 2);
    let session = e.diagnostic().await;
    e.ask_and_grade(&session).await;
    e.sessions
        .abandon(USER, topic_id(), session.id)
        .await
        .unwrap();
    assert_eq!(e.session(session.id).status, TutorSessionStatus::Abandoned);
    assert_eq!(diagnostic_evidence(&e).len(), 1);
    assert_eq!(e.level_of("s0"), 0);
    assert_eq!(branch_status(&e), BranchStatus::NotStarted);
    // The open slot of the follow-up never existed; the tools now refuse.
    let outcome = e
        .tools
        .next_question(&e.call(&session, None))
        .await
        .unwrap();
    assert_eq!(outcome, ExamOutcome::Refused(ExamRefusal::SlotNotOpen));
}

#[tokio::test]
async fn an_estimated_skill_takes_a_lower_placement_and_is_confirmed() {
    let e = env(vec![grade("incorrect"), grade("incorrect")], SECOND).await;
    fresh(&e, 1);
    {
        let mut s = e.repo.0.lock().unwrap();
        let skill = &mut s.skill_trees[0].1[0].skills[0];
        skill.level = domain::SkillLevel::new(3).unwrap();
        skill.estimated = true;
        skill.peak_level = domain::SkillLevel::ZERO;
        s.skill_trees[0].1[0].status = BranchStatus::Learning;
    }
    let session = e.diagnostic().await;
    e.ask_and_grade(&session).await;
    e.ask_and_grade(&session).await;
    let end = e.next(&session).await;
    assert_eq!(end["summary"]["levels"], json!({"s0": 0}));
    let s0 = skill(&e, "s0");
    assert_eq!((s0.level.get(), s0.estimated), (0, false));
    assert_eq!(
        level_changes(&e.session(session.id)),
        vec![("s0".to_owned(), 3, 0)]
    );
    assert_eq!(branch_status(&e), BranchStatus::Learning);
}

#[tokio::test]
async fn a_repeated_diagnostic_restores_a_demoted_skill_but_never_goes_above_the_peak() {
    let e = env(
        vec![
            grade("correct"),
            grade("correct"), // first: placed at 3
            grade("correct"),
            grade("correct"), // second: placement 3 again
        ],
        SECOND,
    )
    .await;
    fresh(&e, 1);
    let first = e.diagnostic().await;
    e.ask_and_grade(&first).await;
    e.ask_and_grade(&first).await;
    e.next(&first).await;
    assert_eq!(e.level_of("s0"), 3);

    // Demoted to 1 meanwhile, with the peak still 3.
    {
        let mut s = e.repo.0.lock().unwrap();
        s.skill_trees[0].1[0].skills[0].level = domain::SkillLevel::new(1).unwrap();
    }
    e.advance(Span::days(2));
    let second = e.diagnostic().await;
    e.ask_and_grade(&second).await;
    e.ask_and_grade(&second).await;
    e.next(&second).await;
    assert_eq!(e.level_of("s0"), 3, "restored to what was gained");
    assert_eq!(skill(&e, "s0").peak_level.get(), 3);
    assert_eq!(
        level_changes(&e.session(second.id)),
        vec![("s0".to_owned(), 1, 3)]
    );
}

#[tokio::test]
async fn four_skills_answered_at_medium_and_hard_are_all_placed() {
    // The plan of a longer branch (the medium-only skills) is covered by the
    // domain tests; here every skill gets its two questions.
    let grades = (0..8).map(|_| grade("correct")).collect();
    let e = env(grades, SECOND).await;
    fresh(&e, 4);
    let session = e.diagnostic().await;
    for _ in 0..8 {
        e.ask_and_grade(&session).await;
    }
    let end = e.next(&session).await;
    assert_eq!(end["done"], true);
    assert_eq!(
        end["summary"]["levels"],
        json!({"s0": 3, "s1": 3, "s2": 3, "s3": 3})
    );
    assert_eq!(
        e.repo
            .0
            .lock()
            .unwrap()
            .tutor_slots
            .iter()
            .filter(|(_, s)| s.status == SlotStatus::Graded)
            .count(),
        8
    );
}

/// Marks the slot of the plan at `position` as it was before it was graded.
fn unsettle(e: &Env, position: u32) -> domain::Slot {
    let mut s = e.repo.0.lock().unwrap();
    let row = &mut s
        .tutor_slots
        .iter_mut()
        .find(|(_, x)| x.position == position)
        .unwrap()
        .1;
    let graded = row.clone();
    row.status = SlotStatus::Pending;
    row.verdict = None;
    row.feedback = None;
    row.graded_at = None;
    graded
}

#[tokio::test]
async fn the_answer_of_the_turn_is_graded_before_the_older_pending_slots() {
    // s0's medium is late and stays pending. The turn that answers s1's
    // question, with a Grader that takes a third of the deadline, is graded
    // first; the retry of s0 gets what is left and finds the Grader late
    // again. With the retry first it would have spent everything.
    let timeout = Duration::from_millis(300);
    let gate = Arc::new(tokio::sync::Notify::new());
    let e = env(
        vec![
            late(),                      // turn 1: s0 medium
            bad(),                       // turn 2, next_question: the retry fails
            gate_then("correct", &gate), // turn 2, grade_answer: s1 medium, slowly
            late(),                      // ... then the retry of s0, with the rest
        ],
        timeout,
    )
    .await;
    fresh(&e, 2);
    let session = e.diagnostic().await;
    let (_, r) = e.ask_and_grade(&session).await;
    assert_eq!(r["verdict"], "pending");

    let question = e.next(&session).await;
    assert_eq!(question["skill"]["key"], "s1");
    e.advance(Span::minutes(1));
    let message = e.say(&session, "Una risposta.").await;
    let id = question["slot_id"].as_str().unwrap();
    let release = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        gate.notify_one();
    };
    let started = std::time::Instant::now();
    let (outcome, ()) = tokio::join!(e.grade(&session, message, id), release);
    assert_eq!(done(outcome.unwrap())["verdict"], "correct");
    assert!(started.elapsed() < timeout * 2, "{:?}", started.elapsed());

    let slots = e.repo.0.lock().unwrap().tutor_slots.clone();
    let medium = |k: &str| {
        slots
            .iter()
            .map(|(_, s)| s)
            .find(|s| s.plan.skill_key.as_ref().is_some_and(|x| x.as_str() == k))
            .unwrap()
            .clone()
    };
    assert_eq!(medium("s1").status, SlotStatus::Graded);
    // Both retries were real attempts.
    assert_eq!(
        (medium("s0").status, medium("s0").retry_count),
        (SlotStatus::Pending, 2)
    );
    assert_eq!(diagnostic_evidence(&e).len(), 1);
}

#[tokio::test]
async fn a_slot_graded_between_the_result_and_the_finish_is_placed_at_the_finish() {
    let e = env(vec![grade("correct"), grade("correct"), bad()], SECOND).await;
    fresh(&e, 1);
    let session = e.diagnostic().await;
    e.ask_and_grade(&session).await;
    e.ask_and_grade(&session).await;
    // The hard question was left pending when the result is read (its evidence
    // is there: the grading that stored the verdict wrote it)...
    let graded = unsettle(&e, 1);
    // ... and is graded by another call just before the session finishes,
    // so that call finds no finished session to place on.
    e.repo.0.lock().unwrap().before_session_update = Some(Box::new(move |s| {
        let row = &mut s
            .tutor_slots
            .iter_mut()
            .find(|(_, x)| x.id == graded.id)
            .unwrap()
            .1;
        *row = graded;
    }));
    let end = e.next(&session).await;
    // What the Tutor was told is what the result was computed from.
    assert_eq!(
        end["summary"],
        json!({"levels": {}, "under_evaluation": ["s0"]})
    );
    let stored = e.session(session.id);
    assert_eq!(stored.status, TutorSessionStatus::Finished);
    assert_eq!(level_changes(&stored), vec![("s0".to_owned(), 0, 3)]);
    assert_eq!(stored.result.as_ref().unwrap().pending_count, 0);
    assert_eq!(e.level_of("s0"), 3);
}

#[tokio::test]
async fn completing_again_after_a_crash_reports_the_same_level_changes() {
    let e = env(vec![grade("correct"), grade("correct")], SECOND).await;
    fresh(&e, 1);
    let session = e.diagnostic().await;
    e.ask_and_grade(&session).await;
    e.ask_and_grade(&session).await;
    let topic = e.topic().await;
    let stored = e.session(session.id);

    // The placement ran, the session did not finish: the next call runs it again.
    let first = e.placement.complete(USER, &topic, &stored).await.unwrap();
    assert_eq!(first.result.level_changes.len(), 1);
    assert_eq!(e.level_of("s0"), 3);
    let again = e.placement.complete(USER, &topic, &stored).await.unwrap();
    assert_eq!(again.result, first.result);
    assert_eq!(again.summary, first.summary);
}

#[tokio::test]
async fn a_previous_diagnostic_that_placed_nothing_does_not_make_this_a_repeat() {
    let e = env(
        vec![
            grade("correct"), // first session: s0 medium
            bad(),            // its hard question stays pending
            bad(),            // the retry of the last turn
            grade("correct"),
            grade("correct"), // second session: placed at 3
        ],
        SECOND,
    )
    .await;
    fresh(&e, 1);
    let first = e.diagnostic().await;
    e.ask_and_grade(&first).await;
    let (_, r) = e.ask_and_grade(&first).await;
    assert_eq!(r["verdict"], "pending");
    let end = e.next(&first).await;
    assert_eq!(end["summary"]["under_evaluation"], json!(["s0"]));
    assert_eq!(
        e.session(first.id).status,
        TutorSessionStatus::Finished,
        "the first diagnostic is over, with s0 still under evaluation"
    );

    // The person is at level 1, which is also the most they ever reached.
    {
        let mut s = e.repo.0.lock().unwrap();
        let skill = &mut s.skill_trees[0].1[0].skills[0];
        skill.level = domain::SkillLevel::new(1).unwrap();
        skill.peak_level = domain::SkillLevel::new(1).unwrap();
    }
    e.advance(Span::days(2));
    let second = e.diagnostic().await;
    e.ask_and_grade(&second).await;
    e.ask_and_grade(&second).await;
    e.next(&second).await;
    // The first measurement of s0: it takes the placement, not just what
    // the peak allows back.
    assert_eq!(e.level_of("s0"), 3);
    assert_eq!(skill(&e, "s0").peak_level.get(), 3);
}

#[tokio::test]
async fn seven_skills_ask_two_medium_only_questions_and_place_them_at_two() {
    let e = env((0..12).map(|_| grade("correct")).collect(), SECOND).await;
    {
        let mut s = e.repo.0.lock().unwrap();
        let skills = &mut s.skill_trees[0].1[0].skills;
        for (i, name) in ["s4", "s5", "s6"].into_iter().enumerate() {
            let mut extra = skills[3].clone();
            extra.key = key(name);
            extra.position = 4 + u32::try_from(i).unwrap();
            skills.push(extra);
        }
    }
    fresh(&e, 7);
    let single_from = domain::diagnostic_single_question_from(7);
    assert_eq!(single_from, 5);
    let session = e.diagnostic().await;
    let mut asked = Vec::new();
    for _ in 0..12 {
        let (q, _) = e.ask_and_grade(&session).await;
        asked.push((
            q["skill"]["key"].as_str().unwrap().to_owned(),
            q["difficulty"].as_str().unwrap().to_owned(),
        ));
    }
    let expected: Vec<(String, String)> = (0..7)
        .flat_map(|i| {
            let mut v = vec![(format!("s{i}"), "medium".to_owned())];
            if i < single_from {
                v.push((format!("s{i}"), "hard".to_owned()));
            }
            v
        })
        .collect();
    assert_eq!(asked, expected);
    let end = e.next(&session).await;
    assert_eq!(end["done"], true);
    assert_eq!(
        end["summary"]["levels"],
        json!({"s0": 3, "s1": 3, "s2": 3, "s3": 3, "s4": 3, "s5": 2, "s6": 2})
    );
    assert_eq!(e.level_of("s6"), 2);
    assert_eq!(level_changes(&e.session(session.id)).len(), 7);
}

#[tokio::test]
async fn a_void_follow_up_places_the_skill_on_its_medium_answer_alone() {
    let e = env(vec![grade("correct")], SECOND).await;
    fresh(&e, 1);
    let session = e.diagnostic().await;
    e.ask_and_grade(&session).await;
    // The hard question is handed out and then closed without an answer.
    let hard = e.next(&session).await;
    assert_eq!(hard["difficulty"], "hard");
    {
        let mut s = e.repo.0.lock().unwrap();
        let row = &mut s
            .tutor_slots
            .iter_mut()
            .find(|(_, x)| x.position == 1)
            .unwrap()
            .1;
        row.status = SlotStatus::Void;
    }
    let end = e.next(&session).await;
    assert_eq!(end["done"], true);
    assert_eq!(
        end["summary"],
        json!({"levels": {"s0": 2}, "under_evaluation": []})
    );
    assert_eq!(e.level_of("s0"), 2);
}

// ---------------------------------------------- the tutor_grading job

use crate::tutor_grading_tests::{grading_jobs, runner};

#[tokio::test]
async fn the_job_places_a_skill_whose_medium_answer_was_pending_at_the_end() {
    let e = env(
        vec![
            late(),           // the medium is late: pending
            bad(),            // the retry at the end of the plan fails
            grade("correct"), // the job
        ],
        Duration::from_millis(50),
    )
    .await;
    fresh(&e, 1);
    let session = e.diagnostic().await;
    e.ask_and_grade(&session).await;
    let end = e.next(&session).await;
    assert_eq!(end["done"], true);
    assert_eq!(e.session(session.id).result.unwrap().pending_count, 1);
    assert_eq!(
        grading_jobs(&e).len(),
        1,
        "the end of the session queued it"
    );

    assert!(runner(&e).run_next().await.unwrap());
    let stored = e.session(session.id);
    assert_eq!(stored.result.as_ref().unwrap().pending_count, 0);
    assert_eq!(level_changes(&stored), vec![("s0".to_owned(), 0, 2)]);
    assert_eq!(e.level_of("s0"), 2);
    assert!(e.events.snapshot().iter().any(|ev| matches!(&ev.payload,
        domain::TopicEventPayload::SessionUpdated(s)
            if s.id == session.id && s.result.as_ref().is_some_and(|r| r.pending_count == 0))));
}

#[tokio::test]
async fn a_voided_follow_up_places_the_skill_on_the_medium_alone() {
    let e = env(
        vec![
            grade("correct"), // medium
            late(),           // hard: pending
            bad(),            // the retry at the end of the plan
            bad(),            // the job, three attempts
            bad(),
            bad(),
        ],
        Duration::from_millis(50),
    )
    .await;
    fresh(&e, 1);
    let session = e.diagnostic().await;
    e.ask_and_grade(&session).await;
    let (hard, result) = e.ask_and_grade(&session).await;
    assert_eq!(hard["difficulty"], "hard");
    assert_eq!(result["verdict"], "pending");
    let end = e.next(&session).await;
    assert_eq!(end["done"], true);
    assert_eq!(e.level_of("s0"), 0, "under evaluation: not placed yet");

    assert!(runner(&e).run_next().await.unwrap());
    let slots = e.repo.0.lock().unwrap().tutor_slots.clone();
    assert_eq!(
        slots
            .iter()
            .filter(|(_, s)| s.status == SlotStatus::Void)
            .count(),
        1
    );
    let stored = e.session(session.id);
    assert_eq!(stored.result.as_ref().unwrap().pending_count, 0);
    assert_eq!(level_changes(&stored), vec![("s0".to_owned(), 0, 2)]);
    assert_eq!(e.level_of("s0"), 2);
}

#[tokio::test]
async fn a_voided_medium_leaves_the_skill_as_estimated() {
    let e = env(
        vec![late(), bad(), bad(), bad(), bad()],
        Duration::from_millis(50),
    )
    .await;
    fresh(&e, 1);
    e.repo.0.lock().unwrap().skill_trees[0].1[0].skills[0].estimated = true;
    let session = e.diagnostic().await;
    e.ask_and_grade(&session).await;
    e.next(&session).await;
    assert!(runner(&e).run_next().await.unwrap());
    let slot = e.slot();
    assert_eq!(slot.status, SlotStatus::Void);
    let s0 = skill(&e, "s0");
    assert!(s0.estimated);
    assert_eq!(e.level_of("s0"), 0);
    let stored = e.session(session.id);
    assert_eq!(stored.result.as_ref().unwrap().pending_count, 0);
    assert_eq!(stored.result.unwrap().level_changes.len(), 0);
    assert_eq!(diagnostic_evidence(&e).len(), 0);
}

#[tokio::test]
async fn the_job_places_the_skill_of_a_slot_voided_before_its_hooks_ran() {
    let e = env(
        vec![grade("correct"), late(), bad()],
        Duration::from_millis(50),
    )
    .await;
    fresh(&e, 1);
    let session = e.diagnostic().await;
    e.ask_and_grade(&session).await;
    e.ask_and_grade(&session).await;
    let end = e.next(&session).await;
    assert_eq!(end["done"], true);
    assert_eq!(e.level_of("s0"), 0, "under evaluation");
    // A crash after the follow-up was voided, before the placement followed.
    let mut pending = e
        .repo
        .0
        .lock()
        .unwrap()
        .tutor_slots
        .iter()
        .map(|(_, s)| s.clone())
        .find(|s| s.status == SlotStatus::Pending)
        .unwrap();
    pending.void().unwrap();
    e.repo.update_slot(USER, &pending).await.unwrap();

    assert!(runner(&e).run_next().await.unwrap());
    let stored = e.session(session.id);
    assert_eq!(stored.result.as_ref().unwrap().pending_count, 0);
    assert_eq!(level_changes(&stored), vec![("s0".to_owned(), 0, 2)]);
    assert_eq!(e.level_of("s0"), 2);
}

#[tokio::test]
async fn the_job_places_the_skill_of_a_slot_graded_before_its_placement_ran() {
    let e = env(vec![late(), bad()], Duration::from_millis(50)).await;
    fresh(&e, 1);
    let session = e.diagnostic().await;
    e.ask_and_grade(&session).await;
    e.next(&session).await;
    assert_eq!(e.level_of("s0"), 0);
    // A crash between the claim and the placement: the verdict and its
    // evidence are stored, the skill is not placed.
    let mut slot = e.slot();
    let answer = slot.answer_message_id.unwrap();
    slot.grade(
        "q".into(),
        answer,
        domain::SlotVerdict::Correct,
        Some("f".into()),
        *e.clock.0.lock().unwrap(),
    )
    .unwrap();
    e.repo.update_slot(USER, &slot).await.unwrap();
    let topic = e.topic().await;
    e.grading
        .ensure_evidence(USER, &topic, &slot)
        .await
        .unwrap();
    assert_eq!(diagnostic_evidence(&e).len(), 1);

    assert!(runner(&e).run_next().await.unwrap());
    let stored = e.session(session.id);
    assert_eq!(stored.result.as_ref().unwrap().pending_count, 0);
    assert_eq!(level_changes(&stored), vec![("s0".to_owned(), 0, 2)]);
    assert_eq!(e.level_of("s0"), 2);
}
