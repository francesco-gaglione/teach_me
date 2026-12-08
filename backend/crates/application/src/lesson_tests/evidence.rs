//! Skill evidence from lesson attempts (`skills.md` §6), over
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
    // Diagnostics have their own rules (§7.4): saved pending, graded at completion.
    let stored = env.send(&lesson, open_attempt_on("dg")).await;
    assert_eq!(stored[0].outcome, Outcome::Pending, "dg is deferred");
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

// ------------------------------------------------ diagnostics and assessments

const EMPTY_DRAFT: &str = r#"{"records":[],"terms":[],"cards":[]}"#;

fn key_of(s: &str) -> domain::SkillKey {
    domain::SkillKey::parse(s).unwrap()
}

fn lvl(n: u8) -> domain::SkillLevel {
    domain::SkillLevel::new(n).unwrap()
}

impl LessonEnv {
    async fn edit_skill(&self, key: &str, f: impl FnOnce(&mut Skill)) {
        let mut skill = self.skill(key);
        f(&mut skill);
        self.f
            .repo
            .update_skill(OWNER, self.f.topic, &skill)
            .await
            .unwrap();
    }

    fn branch_status(&self) -> domain::BranchStatus {
        let s = self.f.repo.0.lock().unwrap();
        s.skill_trees[0].1[0].status
    }

    async fn diagnostic(&self, skills: &[&str]) -> Lesson {
        self.store_generated(
            domain::TopicMode::Socratic,
            domain::LessonKind::Diagnostic,
            Some(key_of("main")),
            diagnostic_doc(skills),
            plan_json(),
        )
        .await
    }

    /// Answers the questions of a diagnostic in document order: `true` is a
    /// question the scripted Grader will find correct.
    async fn answer_diagnostic(&self, lesson: &Lesson, blocks: &[&str]) {
        // A request takes one open answer.
        for b in blocks {
            let body = json!({"attempts": [
                {"block_id": b, "attempt_number": 1, "answer": {"text": "risposta"}}
            ]});
            self.send(lesson, body).await;
        }
    }

    async fn run_job(&self, lesson: &Lesson) -> Job {
        completed(self, lesson).await
    }
}

fn verdicts(v: &[&str]) -> Vec<Vec<Step>> {
    v.iter().map(|v| say(&grade_json(v, Value::Null))).collect()
}

fn script(grades: &[&str], tail: &[&str]) -> Vec<Vec<Step>> {
    let mut s = verdicts(grades);
    s.extend(tail.iter().map(|t| say(t)));
    s
}

const BLOCKS: [&str; 4] = ["stops_medium", "stops_hard", "iso_medium", "iso_hard"];

#[tokio::test]
async fn a_diagnostic_places_every_skill_and_writes_its_evidence() {
    // stops: both right; iso: only the medium one.
    let env = LessonEnv::new(script(
        &["correct", "correct", "correct", "incorrect"],
        &[EMPTY_DRAFT],
    ))
    .await
    .with_photo_skills()
    .await;
    let lesson = env.diagnostic(&["stops", "iso"]).await;
    env.answer_diagnostic(&lesson, &BLOCKS).await;
    assert!(
        env.evidence_rows().is_empty(),
        "nothing before the job grades"
    );

    let job = env.run_job(&lesson).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_eq!(env.steps(), ["grading", "assessing", "recording", "saving"]);

    let (stops, iso, shutter) = (env.skill("stops"), env.skill("iso"), env.skill("shutter"));
    assert_eq!(
        (stops.level, stops.peak_level, stops.estimated),
        (lvl(3), lvl(3), false)
    );
    assert_eq!((iso.level, iso.peak_level), (lvl(2), lvl(2)));
    assert_eq!(
        shutter.level,
        lvl(0),
        "a skill the diagnostic did not ask about"
    );
    assert!(stops.level_changed_at.is_some());
    let rows = env.evidence_rows();
    assert_eq!(rows.len(), 4);
    assert!(
        rows.iter()
            .all(|r| r.evidence.source == EvidenceSource::Diagnostic
                && r.evidence.recall == Recall::Unprompted
                && r.lesson_id == Some(lesson.id))
    );
    let results: Vec<EvidenceResult> = rows.iter().map(|r| r.evidence.result).collect();
    assert_eq!(
        results,
        [
            EvidenceResult::Pass,
            EvidenceResult::Pass,
            EvidenceResult::Pass,
            EvidenceResult::Neutral
        ]
    );
    // The branch is out of its diagnosis: the next step is no longer the diagnostic.
    assert_eq!(env.branch_status(), domain::BranchStatus::Learning);
}

#[tokio::test]
async fn a_skill_with_only_the_medium_question_is_placed_two_or_zero() {
    let env = LessonEnv::new(script(&["correct", "incorrect"], &[EMPTY_DRAFT]))
        .await
        .with_photo_skills()
        .await;
    let mut doc = diagnostic_doc(&["stops", "iso"]);
    doc["blocks"]
        .as_array_mut()
        .unwrap()
        .retain(|b| !["stops_hard", "iso_hard"].contains(&b["id"].as_str().unwrap_or("")));
    let lesson = env
        .store_generated(
            domain::TopicMode::Socratic,
            domain::LessonKind::Diagnostic,
            Some(key_of("main")),
            doc,
            plan_json(),
        )
        .await;
    env.answer_diagnostic(&lesson, &["stops_medium", "iso_medium"])
        .await;
    assert_eq!(env.run_job(&lesson).await.status, JobStatus::Succeeded);
    assert_eq!(env.skill("stops").level, lvl(2));
    assert_eq!(env.skill("iso").level, lvl(0));
}

#[tokio::test]
async fn a_repeated_diagnostic_restores_a_demoted_skill_but_never_raises_it() {
    // First: medium right, hard wrong -> 2. Second: both right -> placement 3.
    let mut replies = script(&["correct", "incorrect"], &[EMPTY_DRAFT]);
    replies.extend(script(&["correct", "correct"], &[EMPTY_DRAFT]));
    let env = LessonEnv::new(replies).await.with_photo_skills().await;
    let first = env.diagnostic(&["stops"]).await;
    env.answer_diagnostic(&first, &BLOCKS[..2]).await;
    assert_eq!(env.run_job(&first).await.status, JobStatus::Succeeded);
    assert_eq!(
        (env.skill("stops").level, env.skill("stops").peak_level),
        (lvl(2), lvl(2))
    );

    // A demotion since.
    env.edit_skill("stops", |s| s.level = lvl(1)).await;
    env.f.clock.set(at(10, 15));
    let second = env.diagnostic(&["stops"]).await;
    env.answer_diagnostic(&second, &BLOCKS[..2]).await;
    assert_eq!(env.run_job(&second).await.status, JobStatus::Succeeded);
    let stops = env.skill("stops");
    // Restored up to what was earned (2), not up to this placement (3).
    assert_eq!((stops.level, stops.peak_level), (lvl(2), lvl(2)));
}

#[tokio::test]
async fn a_repeated_diagnostic_does_not_lower_an_earned_level() {
    let mut replies = script(&["correct", "correct"], &[EMPTY_DRAFT]);
    replies.extend(script(&["incorrect", "incorrect"], &[]));
    let env = LessonEnv::new(replies).await.with_photo_skills().await;
    let first = env.diagnostic(&["stops"]).await;
    env.answer_diagnostic(&first, &BLOCKS[..2]).await;
    assert_eq!(env.run_job(&first).await.status, JobStatus::Succeeded);
    assert_eq!(env.skill("stops").level, lvl(3));
    env.f.clock.set(at(10, 15));
    let second = env.diagnostic(&["stops"]).await;
    env.answer_diagnostic(&second, &BLOCKS[..2]).await;
    assert_eq!(env.run_job(&second).await.status, JobStatus::Succeeded);
    assert_eq!(
        env.skill("stops").level,
        lvl(3),
        "placement 0 does not lower it"
    );
}

#[tokio::test]
async fn a_diagnostic_lowers_an_estimated_skill_and_confirms_it() {
    let env = LessonEnv::new(script(
        &["incorrect", "incorrect", "correct", "correct"],
        &[EMPTY_DRAFT],
    ))
    .await
    .with_photo_skills()
    .await;
    env.edit_skill("stops", |s| {
        s.estimated = true;
        s.level = lvl(3);
    })
    .await;
    env.edit_skill("iso", |s| {
        s.estimated = true;
        s.level = lvl(1);
    })
    .await;
    let lesson = env.diagnostic(&["stops", "iso"]).await;
    env.answer_diagnostic(&lesson, &BLOCKS).await;
    assert_eq!(env.run_job(&lesson).await.status, JobStatus::Succeeded);
    let (stops, iso) = (env.skill("stops"), env.skill("iso"));
    assert_eq!(
        (stops.level, stops.estimated),
        (lvl(0), false),
        "lowered by the placement"
    );
    assert_eq!(
        (iso.level, iso.estimated),
        (lvl(3), false),
        "estimate raised too"
    );
}

#[tokio::test]
async fn a_retry_of_the_completion_job_places_and_writes_nothing_twice() {
    // The Recorder fails after the `assessing` step: the retry runs it again.
    let env = LessonEnv::new(script(
        &["correct", "correct", "correct", "incorrect"],
        &["no", "no", EMPTY_DRAFT],
    ))
    .await
    .with_photo_skills()
    .await;
    let lesson = env.diagnostic(&["stops", "iso"]).await;
    env.answer_diagnostic(&lesson, &BLOCKS).await;
    let failed = env.run_job(&lesson).await;
    assert_eq!(failed.status, JobStatus::Failed);
    let before: Vec<_> = ["stops", "iso"].map(|k| env.skill(k)).to_vec();
    assert_eq!(env.evidence_rows().len(), 4);

    env.f
        .jobs
        .retry(OWNER, env.f.topic, failed.id)
        .await
        .unwrap();
    assert!(env.runner().run_next().await.unwrap());
    assert_eq!(env.job(failed.id).status, JobStatus::Succeeded);
    assert_eq!(env.evidence_rows().len(), 4, "no row twice");
    let after: Vec<_> = ["stops", "iso"].map(|k| env.skill(k)).to_vec();
    assert_eq!(before, after, "the placement is not applied again");
}

/// A branch assessment of `stops` (closed `q1`) and `iso` (open `oa1`).
fn assessment_doc() -> Value {
    let mut doc = doc_with_retryable_exercises();
    doc["blocks"].as_array_mut().unwrap().retain(|b| {
        let exercise = matches!(
            b["type"].as_str(),
            Some(
                "quiz_single"
                    | "quiz_multi"
                    | "fill_blank"
                    | "order_steps"
                    | "flashcard"
                    | "open_answer"
            )
        );
        !exercise || ["q1", "oa1"].contains(&b["id"].as_str().unwrap_or(""))
    });
    for b in doc["blocks"].as_array_mut().unwrap() {
        match b["id"].as_str().unwrap_or("") {
            "q1" => b["skill"] = json!("stops"),
            "oa1" => {
                b["skill"] = json!("iso");
                b["purpose"] = json!("assessment");
            }
            _ => {}
        }
    }
    doc
}

impl LessonEnv {
    async fn assessment(&self, kind: domain::LessonKind, branch: Option<&str>) -> Lesson {
        self.store_generated(
            domain::TopicMode::Socratic,
            kind,
            branch.map(key_of),
            assessment_doc(),
            plan_json(),
        )
        .await
    }

    fn assessment_row(
        &self,
        id: LessonId,
    ) -> (Option<domain::AssessmentResult>, Option<OffsetDateTime>) {
        let s = self.f.repo.0.lock().unwrap();
        let row = s.lessons.iter().find(|l| l.lesson.id == id).unwrap();
        (
            row.lesson.assessment_result.clone(),
            row.assessment_ended_at,
        )
    }
}

#[tokio::test]
async fn a_passed_branch_assessment_stores_its_result_and_passes_the_branch() {
    let env = LessonEnv::new(script(&["correct"], &[EMPTY_DRAFT]))
        .await
        .with_photo_skills()
        .await;
    for k in ["stops", "iso"] {
        env.edit_skill(k, |s| s.level = lvl(4)).await;
    }
    let lesson = env
        .assessment(domain::LessonKind::BranchAssessment, Some("main"))
        .await;
    env.send(
        &lesson,
        json!({"attempts": [
            {"block_id": "q1", "attempt_number": 1, "answer": {"option": "c"}, "outcome": "correct"},
            {"block_id": "oa1", "attempt_number": 1, "answer": {"text": "risposta"}}
        ]}),
    )
    .await;
    // Evidence is written as soon as an answer is graded, the open one at submit.
    assert_eq!(env.evidence_rows().len(), 2);
    assert_eq!(env.assessment_row(lesson.id), (None, None));

    let job = env.run_job(&lesson).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let (result, ended) = env.assessment_row(lesson.id);
    assert_eq!(
        result,
        Some(domain::AssessmentResult {
            status: domain::AssessmentStatus::Passed,
            failed_skill_keys: vec![],
            integrated_passed: None,
        })
    );
    assert_eq!(ended, Some(at(9, 15)));
    assert_eq!(env.branch_status(), domain::BranchStatus::Passed);
    let rows = env.evidence_rows();
    assert_eq!(rows.len(), 2, "the job added none");
    assert!(
        rows.iter()
            .all(|r| r.evidence.source == EvidenceSource::BranchAssessment
                && r.evidence.recall == Recall::Unprompted)
    );
}

#[tokio::test]
async fn a_failed_assessment_demotes_at_evaluation_and_a_retry_keeps_the_first_end_time() {
    let env = LessonEnv::new(script(&["correct"], &["no", "no", EMPTY_DRAFT]))
        .await
        .with_photo_skills()
        .await;
    for k in ["stops", "iso"] {
        env.edit_skill(k, |s| s.level = lvl(4)).await;
    }
    // An estimate is not confirmed by a demotion (§7.3).
    env.edit_skill("stops", |s| s.estimated = true).await;
    let lesson = env
        .assessment(domain::LessonKind::FinalAssessment, None)
        .await;
    env.send(
        &lesson,
        json!({"attempts": [
            {"block_id": "q1", "attempt_number": 1, "answer": {"option": "a"}, "outcome": "incorrect"},
            {"block_id": "oa1", "attempt_number": 1, "answer": {"text": "risposta"}}
        ]}),
    )
    .await;
    // The wrong answer demoted `stops` at once; the right one is unprompted recall.
    assert_eq!(env.skill("stops").level, lvl(3));
    assert!(env.skill("stops").estimated);
    let fail = &env.evidence_rows()[0];
    assert_eq!(fail.evidence.source, EvidenceSource::FinalAssessment);
    assert_eq!(fail.evidence.result, EvidenceResult::Fail);

    let failed = env.run_job(&lesson).await;
    assert_eq!(
        failed.status,
        JobStatus::Failed,
        "the Recorder is scripted to fail"
    );
    let (result, ended) = env.assessment_row(lesson.id);
    let result = result.unwrap();
    assert_eq!(result.status, domain::AssessmentStatus::Failed);
    assert_eq!(result.failed_skill_keys, vec![key_of("stops")]);
    assert_eq!(ended, Some(at(9, 15)));

    // Time passes before the retry: the end of the assessment does not move.
    env.f.clock.set(at(9, 20));
    env.f
        .jobs
        .retry(OWNER, env.f.topic, failed.id)
        .await
        .unwrap();
    assert!(env.runner().run_next().await.unwrap());
    assert_eq!(env.job(failed.id).status, JobStatus::Succeeded);
    assert_eq!(env.assessment_row(lesson.id).1, ended);
    assert_eq!(env.evidence_rows().len(), 2, "no row twice");
    assert_eq!(env.skill("stops").level, lvl(3), "demoted once");
}

#[tokio::test]
async fn the_integrated_problem_writes_no_evidence_and_decides_the_final_result() {
    let partial = json!({"verdict": "partial", "feedback": "Rivedi.", "misconception": null,
        "follow_up": null, "explained": false, "points_met": [0]})
    .to_string();
    let env = LessonEnv::new(vec![say(&partial)])
        .await
        .with_photo_skills()
        .await;
    let mut doc = assessment_doc();
    doc["blocks"]
        .as_array_mut()
        .unwrap()
        .retain(|b| b["id"] != "q1");
    for b in doc["blocks"].as_array_mut().unwrap() {
        if b["id"] == "oa1" {
            b["purpose"] = json!("integrated");
            b.as_object_mut().unwrap().remove("skill");
            b.as_object_mut().unwrap().remove("rubric");
            b["rubric_points"] = json!(["Primo passo.", "Secondo passo."]);
        }
    }
    let lesson = env
        .store_generated(
            domain::TopicMode::Socratic,
            domain::LessonKind::FinalAssessment,
            None,
            doc,
            plan_json(),
        )
        .await;
    env.send(
        &lesson,
        json!({"attempts": [{"block_id": "oa1", "attempt_number": 1, "answer": {"text": "risposta"}}]}),
    )
    .await;
    assert!(env.evidence_rows().is_empty());
    let job = env.run_job(&lesson).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert!(env.evidence_rows().is_empty());
    let result = env.assessment_row(lesson.id).0.unwrap();
    assert_eq!(result.status, domain::AssessmentStatus::Failed);
    assert_eq!(result.integrated_passed, Some(false));
}

#[tokio::test]
async fn a_real_promotion_clears_the_estimate() {
    let env = LessonEnv::new(vec![]).await.with_photo_skills().await;
    env.edit_skill("stops", |s| {
        s.estimated = true;
        s.level = lvl(1);
    })
    .await;
    let right = || attempt_of("q1", 1, json!({"option": "c"}), Some("correct"));
    let first = env.store_lesson(skilled_doc()).await;
    env.send(&first, right()).await;
    assert_eq!(env.skill("stops").level, lvl(1));
    assert!(env.skill("stops").estimated, "one pass promotes nothing");
    // A day later, in another lesson.
    env.f.clock.set(at(10, 16));
    let second = env.store_lesson(skilled_doc()).await;
    env.send(&second, right()).await;
    let stops = env.skill("stops");
    assert_eq!(stops.level, lvl(2));
    assert!(!stops.estimated);
}

#[tokio::test]
async fn a_first_diagnostic_does_not_lower_a_level_the_skill_already_holds() {
    // A standard topic switched to socratic: level 2 with no diagnostic yet.
    let env = LessonEnv::new(script(&["incorrect", "incorrect"], &[]))
        .await
        .with_photo_skills()
        .await;
    env.edit_skill("stops", |s| {
        s.level = lvl(2);
        s.peak_level = lvl(2);
    })
    .await;
    let lesson = env.diagnostic(&["stops"]).await;
    env.answer_diagnostic(&lesson, &BLOCKS[..2]).await;
    assert_eq!(env.run_job(&lesson).await.status, JobStatus::Succeeded);
    let stops = env.skill("stops");
    assert_eq!(
        (stops.level, stops.peak_level, stops.estimated),
        (lvl(2), lvl(2), false)
    );
}

/// What a chat diagnostic of the `main` branch left behind for `stops`.
enum ChatEnd {
    /// Never finished: one answered question and nothing placed.
    Abandoned,
    /// Finished with both questions graded right: the skill was placed.
    FinishedPlaced,
}

impl LessonEnv {
    /// Stores a chat diagnostic session, its slots and the evidence of its
    /// answers, as the chat path leaves them.
    fn seed_chat_diagnostic(&self, end: ChatEnd) {
        use domain::{
            Difficulty, EvidenceVerdict, OpenedFrom, SessionKind, SessionRef, SessionResult, Slot,
            SlotId, SlotKind, SlotPlan, SlotVerdict, TutorSession, TutorSessionId,
        };
        let session_id = TutorSessionId::new(uuid::Uuid::from_u128(0xC4A7));
        let when = at(8, 10);
        let mut session = TutorSession::diagnostic(
            session_id,
            self.f.topic,
            key_of("main"),
            OpenedFrom::Topic,
            when,
        );
        let questions: &[Difficulty] = match end {
            ChatEnd::Abandoned => &[Difficulty::Medium],
            ChatEnd::FinishedPlaced => &[Difficulty::Medium, Difficulty::Hard],
        };
        let mut slots = Vec::new();
        for (i, difficulty) in questions.iter().enumerate() {
            let plan = SlotPlan {
                kind: SlotKind::Diagnostic,
                skill_key: Some(key_of("stops")),
                difficulty: Some(*difficulty),
                probe: Probe::Standard,
                prepared_text: None,
                rubric: Some("r".to_owned()),
                rubric_points: Vec::new(),
            };
            let position = u32::try_from(i).unwrap();
            let mut slot = Slot::new(
                SlotId::new(uuid::Uuid::from_u128(0x5100 + u128::from(position))),
                session_id,
                position,
                plan,
                when,
            )
            .unwrap();
            let answer =
                domain::MessageId::new(uuid::Uuid::from_u128(0x7700 + u128::from(position)));
            slot.grade("q".to_owned(), answer, SlotVerdict::Correct, None, when)
                .unwrap();
            slots.push(slot);
        }
        match end {
            ChatEnd::Abandoned => session.abandon(None, when).unwrap(),
            ChatEnd::FinishedPlaced => session
                .finish(
                    SessionResult {
                        passed: None,
                        level_changes: Vec::new(),
                        pending_count: 0,
                    },
                    when,
                )
                .unwrap(),
        }
        let mut s = self.f.repo.0.lock().unwrap();
        s.tutor_sessions.push((OWNER, session));
        for slot in slots {
            s.tutor_slots.push((OWNER, slot));
        }
        for (i, _) in questions.iter().enumerate() {
            let evidence = domain::Evidence::new(
                EvidenceSource::Diagnostic,
                EvidenceVerdict::Correct,
                Recall::Unprompted,
                ExerciseClass::Open,
                Probe::Standard,
                Some(SessionRef {
                    kind: SessionKind::Chat,
                    id: session_id.as_uuid(),
                }),
                when,
            )
            .unwrap();
            s.evidence.push((
                OWNER,
                EvidenceRecord {
                    id: domain::EvidenceId::new(uuid::Uuid::from_u128(0xE100 + i as u128)),
                    topic_id: self.f.topic,
                    skill_key: key_of("stops"),
                    evidence,
                    lesson_id: None,
                    block_id: None,
                    attempt_id: None,
                    slot_id: None,
                    card_id: None,
                    level_before: lvl(0),
                    level_after: lvl(0),
                    previous_level_changed_at: None,
                    previous_last_demoted_at: None,
                },
            ));
        }
    }
}

#[tokio::test]
async fn a_chat_diagnostic_that_never_placed_the_skill_does_not_make_the_lesson_a_repeat() {
    let env = LessonEnv::new(script(&["correct", "correct"], &[EMPTY_DRAFT]))
        .await
        .with_photo_skills()
        .await;
    env.seed_chat_diagnostic(ChatEnd::Abandoned);
    let lesson = env.diagnostic(&["stops"]).await;
    env.answer_diagnostic(&lesson, &BLOCKS[..2]).await;
    assert_eq!(env.run_job(&lesson).await.status, JobStatus::Succeeded);
    let stops = env.skill("stops");
    // The first placement: a fresh skill takes it, not max(0, min(3, peak 0)).
    assert_eq!((stops.level, stops.peak_level), (lvl(3), lvl(3)));
}

#[tokio::test]
async fn a_chat_diagnostic_that_placed_the_skill_makes_the_lesson_a_repeat() {
    let env = LessonEnv::new(script(&["correct", "correct"], &[EMPTY_DRAFT]))
        .await
        .with_photo_skills()
        .await;
    env.seed_chat_diagnostic(ChatEnd::FinishedPlaced);
    // Demoted since the chat placement: level 1 of a peak of 2.
    env.edit_skill("stops", |s| {
        s.level = lvl(1);
        s.peak_level = lvl(2);
    })
    .await;
    let lesson = env.diagnostic(&["stops"]).await;
    env.answer_diagnostic(&lesson, &BLOCKS[..2]).await;
    assert_eq!(env.run_job(&lesson).await.status, JobStatus::Succeeded);
    let stops = env.skill("stops");
    // Restored up to the peak, never above what was gained.
    assert_eq!((stops.level, stops.peak_level), (lvl(2), lvl(2)));
}

#[tokio::test]
async fn the_backends_surprise_probe_wins_over_a_missing_or_wrong_one() {
    for model_probe in [None, Some("standard"), Some("teach_back")] {
        let mut doc = socratic_doc(Some("stops"));
        let mut sc = json!({"id": "sc", "type": "open_answer", "question": "Perché?",
            "skill": "stops", "purpose": "surprise_check", "rubric": "Spiega."});
        if let Some(p) = model_probe {
            sc["probe"] = json!(p);
        }
        doc["blocks"].as_array_mut().unwrap().push(sc);
        let plan =
            super::generation::with_skill_keys(plan_json(), &["stops", "stops", "stops", "stops"]);
        let mut env = LessonEnv::new(vec![
            say(&plan.to_string()),
            say(&doc.to_string()),
            say(&grade_json("correct", json!(null))),
        ])
        .await
        .with_photo_skills()
        .await;
        env.socratic = Some(crate::SocraticInput {
            mode: domain::TopicMode::Socratic,
            surprise: Some(crate::SurpriseCheck {
                skill_key: domain::SkillKey::parse("stops").unwrap(),
                skill_name: "stops".into(),
                probe: Probe::EdgeCase,
            }),
        });
        let job = env.generate().await;
        assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
        let (lesson, document) = {
            let s = env.f.repo.0.lock().unwrap();
            (s.lessons[0].lesson.clone(), s.lessons[0].document.clone())
        };
        let block = document["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["id"] == "sc")
            .unwrap()
            .clone();
        assert_eq!(block["probe"], "edge_case", "model probe {model_probe:?}");
        env.send(&lesson, open_attempt_on("sc")).await;
        let rows = env.evidence_rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].evidence.probe, Probe::EdgeCase);
    }
}
