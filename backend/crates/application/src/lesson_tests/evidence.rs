//! Skill evidence from lesson attempts (`skills.md` §6, ticket 34b), over
//! in-memory fakes and a scripted Grader.

use super::*;
use domain::{
    EvidenceRecord, EvidenceResult, EvidenceSource, ExerciseClass, Probe, Recall, Skill,
    SkillRepository, SkillTree, TopicTitle,
};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

const OWNER: domain::UserId = domain::UserId::OWNER;

/// The fixture's exercises, tied to skills: `q1` and `oa1` to `stops`, `qm`
/// to `iso`, `fb` to a key the topic does not have, `fc1` (a flashcard) to
/// `stops`, and `sc` / `dg` as a surprise check and a diagnostic question.
fn skilled_doc() -> Value {
    let mut doc = doc_with_retryable_exercises();
    let blocks = doc["blocks"].as_array_mut().unwrap();
    for b in blocks.iter_mut() {
        let skill = match b["id"].as_str().unwrap_or_default() {
            "q1" | "oa1" | "fc1" => "stops",
            "qm" => "iso",
            "fb" => "ghost",
            _ => continue,
        };
        b["skill"] = json!(skill);
        if b["id"] == "oa1" {
            b["rubric"] = json!("Spiega perché lo stop si compensa.");
        }
    }
    for (id, purpose) in [("sc", "surprise_check"), ("dg", "diagnostic")] {
        let mut b = json!({"id": id, "type": "open_answer", "question": "Perché?", "skill": "stops",
            "purpose": purpose, "rubric": "Spiega."});
        if purpose == "diagnostic" {
            b["difficulty"] = json!("easy");
        }
        blocks.push(b);
    }
    doc
}

fn at(day: u8, hour: u8) -> OffsetDateTime {
    OffsetDateTime::new_utc(
        time::Date::from_calendar_date(2026, time::Month::November, day).unwrap(),
        time::Time::from_hms(hour, 0, 0).unwrap(),
    )
}

fn attempt_of(block: &str, number: u8, answer: Value, outcome: Option<&str>) -> Value {
    let mut a = json!({"block_id": block, "attempt_number": number, "answer": answer,
        "answered_at": t("10:00")});
    if let Some(o) = outcome {
        a["outcome"] = json!(o);
    }
    json!({"attempts": [a]})
}

impl LessonEnv {
    /// A decomposition with the skills `stops`, `iso`, `aperture` and `shutter`, both at level 0.
    async fn with_photo_skills(self) -> Self {
        let title = TopicTitle::parse("Fotografia").unwrap();
        let draft = |key: &str| domain::SkillDraft {
            key: key.into(),
            name: key.into(),
            description: "d".into(),
        };
        let tree = SkillTree::flat(
            &title,
            vec![
                draft("stops"),
                draft("iso"),
                draft("aperture"),
                draft("shutter"),
            ],
        )
        .unwrap();
        self.f
            .repo
            .replace_tree(OWNER, self.f.topic, tree.branches())
            .await
            .unwrap();
        self.f.clock.set(at(9, 15));
        self
    }

    /// Sends a body as the learner answering now: `answered_at` is the
    /// clock's time, as for an app whose clock agrees with the server's.
    async fn send(&self, lesson: &Lesson, mut body: Value) -> Vec<Attempt> {
        let now = domain::Clock::now(self.f.clock.as_ref())
            .format(&Rfc3339)
            .unwrap();
        for a in body["attempts"].as_array_mut().unwrap() {
            a["answered_at"] = json!(now);
        }
        self.attempts()
            .record(OWNER, lesson.id, &body)
            .await
            .unwrap()
    }

    fn evidence_rows(&self) -> Vec<EvidenceRecord> {
        let s = self.f.repo.0.lock().unwrap();
        s.evidence.iter().map(|(_, r)| r.clone()).collect()
    }

    fn skill(&self, key: &str) -> Skill {
        let s = self.f.repo.0.lock().unwrap();
        s.skill_trees
            .iter()
            .flat_map(|(_, b)| b.iter())
            .flat_map(|b| b.skills.iter())
            .find(|k| k.key.as_str() == key)
            .unwrap()
            .clone()
    }
}

#[tokio::test]
async fn a_first_correct_closed_answer_is_unprompted_exercise_evidence() {
    let env = LessonEnv::new(vec![]).await.with_photo_skills().await;
    let lesson = env.store_lesson(skilled_doc()).await;
    let stored = env
        .send(
            &lesson,
            attempt_of("q1", 1, json!({"option": "c"}), Some("correct")),
        )
        .await;
    let rows = env.evidence_rows();
    assert_eq!(rows.len(), 1);
    let (r, e) = (&rows[0], &rows[0].evidence);
    assert_eq!(r.skill_key.as_str(), "stops");
    assert_eq!(
        (e.source, e.result, e.recall, e.exercise_class, e.probe),
        (
            EvidenceSource::Exercise,
            EvidenceResult::Pass,
            Recall::Unprompted,
            ExerciseClass::Closed,
            Probe::Standard
        )
    );
    assert_eq!(e.session.unwrap().id, lesson.id.as_uuid());
    assert_eq!(r.lesson_id, Some(lesson.id));
    assert_eq!(r.block_id.as_deref(), Some("q1"));
    assert_eq!(r.attempt_id, Some(stored[0].id));
    assert_eq!(e.created_at, at(9, 15));
    assert_eq!(
        env.skill("stops").level.get(),
        0,
        "one pass is not a promotion"
    );
}

#[tokio::test]
async fn a_correct_answer_after_a_follow_up_is_guided_follow_up_evidence() {
    let env = LessonEnv::new(vec![
        say(&socratic_grade(
            "incorrect",
            Some((1, "E se cambia il tempo?")),
            false,
        )),
        say(&socratic_grade("correct", None, false)),
    ])
    .await
    .with_photo_skills()
    .await;
    let lesson = env.store_socratic_lesson(skilled_doc()).await;
    env.send(&lesson, open_attempt(1, "boh")).await;
    env.send(&lesson, open_attempt(2, "ora ho capito")).await;
    let rows = env.evidence_rows();
    assert_eq!(rows.len(), 2);
    let first = &rows[0].evidence;
    assert_eq!(
        (
            first.source,
            first.result,
            first.recall,
            first.exercise_class
        ),
        (
            EvidenceSource::Exercise,
            EvidenceResult::Neutral,
            Recall::Unprompted,
            ExerciseClass::Open
        )
    );
    let second = &rows[1].evidence;
    assert_eq!(
        (
            second.source,
            second.result,
            second.recall,
            second.exercise_class
        ),
        (
            EvidenceSource::FollowUp,
            EvidenceResult::Pass,
            Recall::Guided,
            ExerciseClass::Open
        )
    );
}

#[tokio::test]
async fn a_standard_lesson_records_evidence_and_a_partial_changes_nothing() {
    let env = LessonEnv::new(vec![say(&grade_json("partial", json!(null)))])
        .await
        .with_photo_skills()
        .await;
    let lesson = env.store_lesson(skilled_doc()).await;
    env.send(&lesson, open_attempt(1, "quasi")).await;
    let rows = env.evidence_rows();
    assert_eq!(rows.len(), 1);
    let e = &rows[0].evidence;
    assert_eq!(
        (e.source, e.result),
        (EvidenceSource::Exercise, EvidenceResult::Neutral)
    );
    let skill = env.skill("stops");
    assert_eq!(skill.level.get(), 0);
    assert_eq!(skill.level_changed_at, None);
    assert_eq!(skill.recheck_due_at, None);
}

#[tokio::test]
async fn a_pending_answer_writes_nothing_and_its_regrade_writes_one_row_once() {
    let env = LessonEnv::new(vec![say("no"), say(&grade_json("correct", json!(null)))])
        .await
        .with_photo_skills()
        .await;
    let lesson = env.store_lesson(skilled_doc()).await;
    let first = env.send(&lesson, open_attempt(1, "risposta")).await;
    assert_eq!(first[0].outcome, Outcome::Pending);
    assert!(env.evidence_rows().is_empty(), "pending writes nothing");

    let graded = env.send(&lesson, open_attempt(1, "risposta")).await;
    assert_eq!(graded[0].outcome, Outcome::Correct);
    assert_eq!(env.evidence_rows().len(), 1);
    assert_eq!(env.evidence_rows()[0].attempt_id, Some(first[0].id));

    // The app resends its queue once more: the attempt is graded, nothing new.
    let calls = env.calls();
    env.send(&lesson, open_attempt(1, "risposta")).await;
    assert_eq!(env.calls(), calls, "no new grading");
    assert_eq!(env.evidence_rows().len(), 1);
}

#[tokio::test]
async fn grading_at_completion_writes_exactly_one_row() {
    let env = LessonEnv::new(vec![
        say("no"),
        say(&grade_json("correct", json!(null))),
        say("{}"),
        say("{}"),
    ])
    .await
    .with_photo_skills()
    .await;
    let lesson = env.store_lesson(skilled_doc()).await;
    env.send(&lesson, open_attempt(1, "risposta")).await;
    assert!(env.evidence_rows().is_empty());
    completed(&env, &lesson).await;
    let rows = env.evidence_rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].evidence.result, EvidenceResult::Pass);
    assert_eq!(rows[0].block_id.as_deref(), Some("oa1"));
}

#[tokio::test]
async fn a_row_written_later_carries_the_time_the_learner_answered() {
    let env = LessonEnv::new(vec![
        say("no"),
        say(&grade_json("correct", json!(null))),
        say("{}"),
        say("{}"),
    ])
    .await
    .with_photo_skills()
    .await;
    let lesson = env.store_lesson(skilled_doc()).await;
    env.send(&lesson, open_attempt(1, "risposta")).await;
    // The sweep at completion runs two days later.
    env.f.clock.set(at(11, 18));
    completed(&env, &lesson).await;
    assert_eq!(env.evidence_rows()[0].evidence.created_at, at(9, 15));

    // A client clock cannot backdate an answer before its lesson existed
    // (test lessons are created on 11/08 at 10:00), nor date it in the future.
    let other = env.store_lesson(skilled_doc()).await;
    let mut body = attempt_of("q1", 1, json!({"option": "c"}), Some("correct"));
    body["attempts"][0]["answered_at"] = json!("2020-01-01T00:00:00.000Z");
    env.attempts().record(OWNER, other.id, &body).await.unwrap();
    assert_eq!(env.evidence_rows()[1].evidence.created_at, at(8, 10));

    let third = env.store_lesson(skilled_doc()).await;
    let mut body = attempt_of("q1", 1, json!({"option": "c"}), Some("correct"));
    body["attempts"][0]["answered_at"] = json!("2030-01-01T00:00:00.000Z");
    env.attempts().record(OWNER, third.id, &body).await.unwrap();
    assert_eq!(env.evidence_rows()[2].evidence.created_at, at(11, 18));
}

#[tokio::test]
async fn a_lost_race_on_the_skill_is_decided_again_and_written_once() {
    let env = LessonEnv::new(vec![]).await.with_photo_skills().await;
    let lesson = env.store_lesson(skilled_doc()).await;
    env.f.repo.0.lock().unwrap().stale_evidence_writes = 1;
    env.send(
        &lesson,
        attempt_of("q1", 1, json!({"option": "c"}), Some("correct")),
    )
    .await;
    assert_eq!(env.evidence_rows().len(), 1, "the retry wrote the row");
    assert_eq!(env.f.repo.0.lock().unwrap().stale_evidence_writes, 0);
}

#[tokio::test]
async fn a_skill_that_keeps_changing_gives_up_after_three_tries_and_keeps_the_grade() {
    let env = LessonEnv::new(vec![]).await.with_photo_skills().await;
    let lesson = env.store_lesson(skilled_doc()).await;
    env.f.repo.0.lock().unwrap().stale_evidence_writes = 3;
    let stored = env
        .send(
            &lesson,
            attempt_of("q1", 1, json!({"option": "c"}), Some("correct")),
        )
        .await;
    assert_eq!(
        stored[0].outcome,
        Outcome::Correct,
        "the learner keeps the grade"
    );
    assert!(
        env.evidence_rows().is_empty(),
        "three stale tries write nothing"
    );
    assert_eq!(env.f.repo.0.lock().unwrap().stale_evidence_writes, 0);

    // The sweep at completion repairs it.
    completed(&env, &lesson).await;
    assert_eq!(env.evidence_rows().len(), 1);
}

#[tokio::test]
async fn completion_does_not_repeat_the_evidence_of_graded_attempts() {
    let env = LessonEnv::new(vec![say("{}"), say("{}")])
        .await
        .with_photo_skills()
        .await;
    let lesson = env.store_lesson(skilled_doc()).await;
    env.send(
        &lesson,
        attempt_of("q1", 1, json!({"option": "c"}), Some("correct")),
    )
    .await;
    completed(&env, &lesson).await;
    assert_eq!(env.evidence_rows().len(), 1);
}

#[tokio::test]
async fn a_closed_second_attempt_is_guided_exercise_evidence() {
    let env = LessonEnv::new(vec![]).await.with_photo_skills().await;
    let lesson = env.store_lesson(skilled_doc()).await;
    env.send(
        &lesson,
        attempt_of("qm", 1, json!({"options": ["b"]}), Some("incorrect")),
    )
    .await;
    env.send(
        &lesson,
        attempt_of("qm", 2, json!({"options": ["a"]}), Some("correct")),
    )
    .await;
    let rows = env.evidence_rows();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].skill_key.as_str(), "iso");
    let (a, b) = (&rows[0].evidence, &rows[1].evidence);
    assert_eq!(
        (a.result, a.recall),
        (EvidenceResult::Neutral, Recall::Unprompted)
    );
    assert_eq!(
        (b.source, b.result, b.recall, b.exercise_class),
        (
            EvidenceSource::Exercise,
            EvidenceResult::Pass,
            Recall::Guided,
            ExerciseClass::Closed
        )
    );
}

fn explanation_scripts() -> Vec<Vec<Step>> {
    vec![
        say(&socratic_grade("incorrect", Some((1, "Perché?")), false)),
        say(&socratic_grade("incorrect", Some((2, "E allora?")), false)),
        say(&socratic_grade(
            "incorrect",
            Some((3, "Prova ancora.")),
            false,
        )),
        say(&socratic_grade("incorrect", None, true)),
    ]
}

async fn four_errors(env: &LessonEnv, lesson: &Lesson) {
    for n in 1..=4 {
        env.send(lesson, open_attempt(n, "no")).await;
    }
}

#[tokio::test]
async fn an_explanation_sets_the_recheck_and_makes_later_answers_on_the_skill_guided() {
    let env = LessonEnv::new(explanation_scripts())
        .await
        .with_photo_skills()
        .await;
    let lesson = env.store_socratic_lesson(skilled_doc()).await;
    four_errors(&env, &lesson).await;
    assert_eq!(env.evidence_rows().len(), 4);
    assert_eq!(env.skill("stops").recheck_due_at, Some(at(10, 15)));
    assert_eq!(env.skill("iso").recheck_due_at, None);

    // Another exercise on the same skill, in the same lesson, after the
    // explanation: guided even at the first attempt.
    env.send(
        &lesson,
        attempt_of("q1", 1, json!({"option": "c"}), Some("correct")),
    )
    .await;
    let last = env.evidence_rows().pop().unwrap();
    assert_eq!(last.block_id.as_deref(), Some("q1"));
    assert_eq!(
        (last.evidence.recall, last.evidence.source),
        (Recall::Guided, EvidenceSource::Exercise)
    );
    // A skill the explanation did not touch stays unprompted.
    env.send(
        &lesson,
        attempt_of("qm", 1, json!({"options": ["a"]}), Some("correct")),
    )
    .await;
    assert_eq!(
        env.evidence_rows().pop().unwrap().evidence.recall,
        Recall::Unprompted
    );
}

#[tokio::test]
async fn an_earlier_recheck_is_kept() {
    let env = LessonEnv::new(explanation_scripts())
        .await
        .with_photo_skills()
        .await;
    let waiting = at(9, 16);
    {
        let mut s = env.f.repo.0.lock().unwrap();
        let skill = s
            .skill_trees
            .iter_mut()
            .flat_map(|(_, b)| b.iter_mut())
            .flat_map(|b| b.skills.iter_mut())
            .find(|k| k.key.as_str() == "stops")
            .unwrap();
        skill.recheck_due_at = Some(waiting);
    }
    let lesson = env.store_socratic_lesson(skilled_doc()).await;
    four_errors(&env, &lesson).await;
    assert_eq!(env.skill("stops").recheck_due_at, Some(waiting));
}

#[tokio::test]
async fn exercises_without_a_known_skill_and_other_kinds_write_no_evidence() {
    let env = LessonEnv::new(vec![
        say(&grade_json("correct", json!(null))),
        say(&grade_json("correct", json!(null))),
    ])
    .await
    .with_photo_skills()
    .await;
    let lesson = env.store_lesson(skilled_doc()).await;
    // Unknown key.
    env.send(
        &lesson,
        attempt_of("fb", 1, json!({"blanks": {"b1": "stop"}}), Some("correct")),
    )
    .await;
    // A flashcard never writes evidence, even with a skill.
    env.send(
        &lesson,
        attempt_of("fc1", 1, json!({"rating": "good"}), None),
    )
    .await;
    // Diagnostics have their own rules (§7.4).
    let stored = env.send(&lesson, open_attempt_on("dg")).await;
    assert_eq!(stored[0].outcome, Outcome::Correct, "dg was graded");
    assert!(env.evidence_rows().is_empty());

    // An exercise with no skill at all.
    let plain = env.store_lesson(doc_with_retryable_exercises()).await;
    env.send(
        &plain,
        attempt_of("q1", 1, json!({"option": "c"}), Some("correct")),
    )
    .await;
    assert!(env.evidence_rows().is_empty());
}

#[tokio::test]
async fn a_partial_surprise_check_fails_unprompted_and_clears_the_recheck() {
    let env = LessonEnv::new(vec![say(&grade_json("partial", json!(null)))])
        .await
        .with_photo_skills()
        .await;
    {
        let mut s = env.f.repo.0.lock().unwrap();
        let skill = s.skill_trees[0]
            .1
            .iter_mut()
            .flat_map(|b| b.skills.iter_mut())
            .find(|k| k.key.as_str() == "stops")
            .unwrap();
        skill.level = domain::SkillLevel::new(2).unwrap();
        skill.recheck_due_at = Some(at(10, 9));
    }
    let lesson = env.store_lesson(skilled_doc()).await;
    env.send(&lesson, open_attempt_on("sc")).await;
    let rows = env.evidence_rows();
    assert_eq!(rows.len(), 1);
    let e = &rows[0].evidence;
    assert_eq!(
        (e.source, e.result, e.recall, e.exercise_class),
        (
            EvidenceSource::SurpriseCheck,
            EvidenceResult::Fail,
            Recall::Unprompted,
            ExerciseClass::Open
        )
    );
    let skill = env.skill("stops");
    assert_eq!(skill.level.get(), 1);
    assert_eq!(skill.recheck_due_at, None);
}

fn open_attempt_on(block: &str) -> Value {
    json!({"attempts": [{"block_id": block, "attempt_number": 1, "answer": {"text": "x"},
        "answered_at": t("10:00")}]})
}

#[tokio::test]
async fn two_independent_passes_a_day_apart_raise_the_level() {
    let env = LessonEnv::new(vec![]).await.with_photo_skills().await;
    let first = env.store_lesson(skilled_doc()).await;
    env.send(
        &first,
        attempt_of("q1", 1, json!({"option": "c"}), Some("correct")),
    )
    .await;
    assert_eq!(env.skill("stops").level.get(), 0);

    env.f.clock.set(at(10, 16));
    let second = env.store_lesson(skilled_doc()).await;
    env.send(
        &second,
        attempt_of("q1", 1, json!({"option": "c"}), Some("correct")),
    )
    .await;
    let skill = env.skill("stops");
    assert_eq!(skill.level.get(), 1);
    assert_eq!(skill.peak_level.get(), 1);
    assert_eq!(skill.level_changed_at, Some(at(10, 16)));
    let last = env.evidence_rows().pop().unwrap();
    assert_eq!((last.level_before.get(), last.level_after.get()), (0, 1));
}
