//! The exam tools over the slots of a surprise session (`chat.md` §6.3-§6.5):
//! `next_question`, `grade_answer`, the pending retries and the evidence, with
//! in-memory repositories and a fake Grader model.

use std::sync::Arc;
use std::time::Duration;

use domain::{
    ChatMessage, ChatRepository, FolderId, MessageId, MessageText, Mission, MissionContent,
    OpenedFrom, SkillDraft, SkillKey, SkillLevel, SkillRepository, SkillTree, SkillsState,
    SlotStatus, SlotVerdict, TargetLevel, Topic, TopicId, TopicMode, TopicRepository, TopicTitle,
    TutorSession, TutorSessionStatus, UserId,
};
use serde_json::{Value, json};
use time::macros::datetime;
use time::{Duration as Span, OffsetDateTime};
use uuid::Uuid;

use crate::exam_tools::{
    ExamCall, ExamOutcome, ExamRefusal, ExamTools, GradeAnswerInput, SessionExamTools,
};
use crate::fakes::{FakeLlm, MemRepo, RecordingEvents, SeqIds, Step, TestClock};
use crate::{
    DiagnosticPlacement, Grader, LessonPrompts, SkillEvidence, SlotGrading, SurpriseChecks,
    TutorSessionService,
};

pub(crate) const USER: UserId = UserId::OWNER;
pub(crate) const NOW: OffsetDateTime = datetime!(2026-12-05 12:00:00 UTC);

pub(crate) fn topic_id() -> TopicId {
    TopicId::new(Uuid::from_u128(1))
}

pub(crate) fn key(s: &str) -> SkillKey {
    SkillKey::parse(s).unwrap()
}

/// What the Grader says, as a script of the fake model.
pub(crate) fn grade(verdict: &str) -> Vec<Step> {
    let text = json!({"verdict": verdict, "feedback": "Manca il perché.", "misconception": null,
        "follow_up": null, "explained": false, "points_met": null})
    .to_string();
    vec![Step::Delta(Box::leak(text.into_boxed_str()))]
}

/// A reply that never comes: the Grader is late.
pub(crate) fn late() -> Vec<Step> {
    vec![Step::Wait(Arc::new(tokio::sync::Notify::new()))]
}

pub(crate) struct Env {
    pub(crate) repo: Arc<MemRepo>,
    pub(crate) clock: Arc<TestClock>,
    pub(crate) events: Arc<RecordingEvents>,
    pub(crate) llm: Arc<FakeLlm>,
    pub(crate) sessions: Arc<TutorSessionService>,
    pub(crate) grading: Arc<SlotGrading>,
    pub(crate) placement: Arc<DiagnosticPlacement>,
    pub(crate) tools: SessionExamTools,
    pub(crate) jobs: Arc<crate::JobService>,
}

/// A socratic topic with a confirmed map (four skills at level 3, so a
/// surprise candidate exists) and a confirmed mission. `grades` are the
/// Grader's replies, in order; it waits `timeout` for each.
#[allow(clippy::too_many_lines)] // one fixture, built in the order it is wired
pub(crate) async fn env(grades: Vec<Vec<Step>>, timeout: Duration) -> Env {
    let repo = Arc::new(MemRepo::default());
    let title = TopicTitle::parse("Rust").unwrap();
    let mut topic = Topic::new(
        topic_id(),
        USER,
        FolderId::new(Uuid::from_u128(5)),
        title.clone(),
        NOW - Span::days(30),
    );
    topic.tutoring_mode = TopicMode::Socratic;
    topic.skills_state = SkillsState::Confirmed;
    topic.target_level = TargetLevel::default();
    repo.0.lock().unwrap().topics.push(topic);
    let draft = |k: &str| SkillDraft {
        key: k.into(),
        name: format!("Skill {k}"),
        description: format!("what {k} is about"),
    };
    let tree = SkillTree::flat(
        &title,
        vec![draft("s0"), draft("s1"), draft("s2"), draft("s3")],
    )
    .unwrap();
    repo.replace_tree(USER, topic_id(), tree.branches())
        .await
        .unwrap();
    for b in &mut repo.0.lock().unwrap().skill_trees[0].1 {
        for s in &mut b.skills {
            s.level = SkillLevel::new(3).unwrap();
            s.peak_level = s.level;
        }
    }
    let content = MissionContent::parse(
        "Learn Rust",
        "I know C",
        &["Own a crate".to_owned()],
        &[],
        &[],
    )
    .unwrap();
    let mut mission = Mission::draft(topic_id(), 1, content, NOW);
    mission.confirm(NOW).unwrap();
    repo.0.lock().unwrap().missions.push(mission);

    let clock = Arc::new(TestClock::new(NOW));
    let history = Arc::new(crate::DiagnosisHistory::new(
        repo.clone(),
        repo.clone(),
        repo.clone(),
    ));
    let recorder = Arc::new(SkillEvidence::new(
        repo.clone(),
        repo.clone(),
        clock.clone(),
        Arc::new(SeqIds::default()),
        history.clone(),
    ));
    let surprise = Arc::new(SurpriseChecks::new(
        repo.clone(),
        repo.clone(),
        recorder.clone(),
        clock.clone(),
    ));
    let events = Arc::new(RecordingEvents::default());
    let diagnostic = Arc::new(DiagnosticPlacement::new(
        repo.clone(),
        repo.clone(),
        repo.clone(),
        history,
        recorder.clone(),
        events.clone(),
        clock.clone(),
        Arc::new(SeqIds::default()),
    ));
    let jobs = crate::fakes::job_service(&repo, events.clone(), clock.clone());
    let sessions = Arc::new(TutorSessionService::new(
        repo.clone(),
        repo.clone(),
        repo.clone(),
        repo.clone(),
        repo.clone(),
        surprise.clone(),
        events.clone(),
        clock.clone(),
        Arc::new(SeqIds::default()),
        jobs.clone(),
    ));
    let llm = FakeLlm::with(grades);
    let grading = Arc::new(SlotGrading::new(
        repo.clone(),
        repo.clone(),
        repo.clone(),
        surprise,
        recorder,
        diagnostic.clone(),
        Arc::new(Grader::new(
            llm.clone(),
            LessonPrompts::embedded().grader,
            1500,
        )),
        crate::fakes::owner_keys(),
        sessions.clone(),
        clock.clone(),
        timeout,
    ));
    let tools = SessionExamTools::new(
        repo.clone(),
        repo.clone(),
        repo.clone(),
        grading.clone(),
        diagnostic.clone(),
        sessions.clone(),
        clock.clone(),
    );
    Env {
        repo,
        clock,
        events,
        llm,
        sessions,
        grading,
        placement: diagnostic,
        tools,
        jobs,
    }
}

/// A fresh message id; the tests share one counter, they never compare ids.
pub(crate) fn next_message_id() -> MessageId {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0x1000);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    MessageId::new(Uuid::from_u128(u128::from(n)))
}

pub(crate) const SECOND: Duration = Duration::from_secs(1);

impl Env {
    pub(crate) fn advance(&self, by: Span) {
        let now = *self.clock.0.lock().unwrap();
        self.clock.set(now + by);
    }

    /// The call of a turn whose person's message is `answer`.
    #[allow(clippy::unused_self)] // reads like the other helpers at the call sites
    pub(crate) fn call(&self, session: &TutorSession, answer: Option<MessageId>) -> ExamCall {
        ExamCall {
            user: USER,
            topic_id: topic_id(),
            session: session.clone(),
            answer,
        }
    }

    /// A message of the person in the session, written now.
    pub(crate) async fn say(&self, session: &TutorSession, text: &str) -> MessageId {
        let id = next_message_id();
        let at = *self.clock.0.lock().unwrap();
        let user = ChatMessage::user(id, topic_id(), MessageText::parse(text).unwrap(), at)
            .in_session(session.id);
        let mut assistant = ChatMessage::assistant_streaming(next_message_id(), topic_id(), at);
        self.repo.insert_turn(&user, &assistant).await.unwrap();
        // Only one message streams at a time: this turn is over.
        assistant.append_text("ok", at);
        assistant.complete(at).unwrap();
        self.repo.save(&assistant).await.unwrap();
        id
    }

    pub(crate) async fn surprise(&self) -> TutorSession {
        let opened = self
            .sessions
            .open(USER, topic_id(), OpenedFrom::Topic)
            .await
            .unwrap();
        assert_eq!(opened.session.mode, domain::TutorMode::Surprise);
        opened.session
    }

    pub(crate) async fn recheck(&self) -> TutorSession {
        self.sessions
            .start_recheck(USER, topic_id(), &key("s0"))
            .await
            .unwrap()
    }

    pub(crate) fn requests(&self) -> Vec<domain::llm::LlmRequest> {
        self.llm.requests.lock().unwrap().clone()
    }

    pub(crate) async fn topic(&self) -> Topic {
        TopicRepository::get(self.repo.as_ref(), USER, topic_id())
            .await
            .unwrap()
            .unwrap()
    }

    pub(crate) fn slot(&self) -> domain::Slot {
        self.repo.0.lock().unwrap().tutor_slots[0].1.clone()
    }

    pub(crate) fn session(&self, id: domain::TutorSessionId) -> TutorSession {
        let s = self.repo.0.lock().unwrap();
        s.tutor_sessions
            .iter()
            .find(|(_, x)| x.id == id)
            .unwrap()
            .1
            .clone()
    }

    pub(crate) fn evidence_count(&self) -> usize {
        self.repo.0.lock().unwrap().evidence.len()
    }

    pub(crate) fn level_of(&self, skill: &str) -> u8 {
        let s = self.repo.0.lock().unwrap();
        s.skill_trees[0]
            .1
            .iter()
            .flat_map(|b| &b.skills)
            .find(|x| x.key.as_str() == skill)
            .unwrap()
            .level
            .get()
    }

    /// `next_question`, then a person's answer one minute later, then
    /// `grade_answer` on it: the two turns of a surprise check.
    pub(crate) async fn ask_and_answer(&self, session: &TutorSession) -> (Value, MessageId) {
        let ExamOutcome::Done(first) = self
            .tools
            .next_question(&self.call(session, None))
            .await
            .unwrap()
        else {
            panic!("next_question refused");
        };
        self.advance(Span::minutes(1));
        let answer = self.say(session, "Perché il valore si sposta.").await;
        (first, answer)
    }

    pub(crate) async fn grade(
        &self,
        session: &TutorSession,
        answer: MessageId,
        slot_id: &str,
    ) -> Result<ExamOutcome, crate::tutor_tools::ToolAbort> {
        self.tools
            .grade_answer(
                &self.call(session, Some(answer)),
                GradeAnswerInput {
                    slot_id: slot_id.to_owned(),
                    question_text: "Cosa succede a un valore dopo un move?".to_owned(),
                },
            )
            .await
    }
}

pub(crate) fn done(outcome: ExamOutcome) -> Value {
    match outcome {
        ExamOutcome::Done(v) => v,
        ExamOutcome::Refused(r) => panic!("refused: {}", r.key()),
    }
}

// ------------------------------------------------------- next_question

#[tokio::test]
async fn next_question_hands_out_the_slot_once_and_is_idempotent() {
    let e = env(vec![], SECOND).await;
    let session = e.surprise().await;
    let slot = e.slot();
    assert_eq!(slot.asked_at, None);

    let first = done(
        e.tools
            .next_question(&e.call(&session, None))
            .await
            .unwrap(),
    );
    assert_eq!(first["slot_id"], slot.id.to_string());
    assert_eq!(first["kind"], "surprise");
    assert_eq!(
        first["skill"]["key"],
        slot.plan.skill_key.as_ref().unwrap().as_str()
    );
    assert!(
        first["skill"]["name"]
            .as_str()
            .unwrap()
            .starts_with("Skill ")
    );
    assert!(
        first["skill"]["description"]
            .as_str()
            .unwrap()
            .starts_with("what ")
    );
    assert_eq!(first["difficulty"], Value::Null);
    assert_eq!(first["prepared_text"], Value::Null);
    assert_eq!(
        (first["remaining"].as_u64(), first["done"].as_bool()),
        (Some(0), Some(false))
    );
    assert!(first.get("summary").is_none(), "{first}");
    assert!(["standard", "edge_case", "teach_back"].contains(&first["probe"].as_str().unwrap()));
    assert_eq!(e.slot().asked_at, Some(NOW));

    // Asking again, later, gives the same slot and keeps the first instant.
    e.advance(Span::minutes(5));
    let again = done(
        e.tools
            .next_question(&e.call(&session, None))
            .await
            .unwrap(),
    );
    assert_eq!(again, first);
    assert_eq!(e.slot().asked_at, Some(NOW));
}

#[tokio::test]
async fn next_question_with_no_question_left_is_done_with_a_summary() {
    let e = env(vec![grade("correct")], SECOND).await;
    let session = e.surprise().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    done(
        e.grade(&session, answer, first["slot_id"].as_str().unwrap())
            .await
            .unwrap(),
    );

    let result = done(
        e.tools
            .next_question(&e.call(&session, None))
            .await
            .unwrap(),
    );
    assert_eq!(result["done"], true);
    assert_eq!(result["slot_id"], Value::Null);
    assert_eq!(result["summary"], json!({"graded": 1, "pending": 0}));
    // A plain surprise session goes on as a free conversation: still active.
    assert_eq!(e.session(session.id).status, TutorSessionStatus::Active);
}

// -------------------------------------------------------- grade_answer

#[tokio::test]
async fn an_incorrect_answer_lowers_the_skill_and_closes_the_slot() {
    let e = env(vec![grade("incorrect")], SECOND).await;
    let session = e.surprise().await;
    let skill = e.slot().plan.skill_key.clone().unwrap();
    let (first, answer) = e.ask_and_answer(&session).await;
    assert_eq!(e.level_of(skill.as_str()), 3);

    let result = done(
        e.grade(&session, answer, first["slot_id"].as_str().unwrap())
            .await
            .unwrap(),
    );
    assert_eq!(
        result,
        json!({"verdict": "incorrect", "reveal": true, "follow_up_allowed": false,
               "feedback": "Manca il perché."})
    );
    let slot = e.slot();
    assert_eq!(slot.status, SlotStatus::Graded);
    assert_eq!(slot.verdict, Some(SlotVerdict::Incorrect));
    assert_eq!(slot.answer_message_id, Some(answer));
    assert_eq!(
        slot.question_text.as_deref(),
        Some("Cosa succede a un valore dopo un move?")
    );
    assert_eq!(e.evidence_count(), 1);
    assert_eq!(
        e.level_of(skill.as_str()),
        2,
        "a failed surprise check lowers the level"
    );
    assert_eq!(e.session(session.id).status, TutorSessionStatus::Active);
}

#[tokio::test]
async fn a_correct_answer_is_an_unprompted_pass() {
    let e = env(vec![grade("correct")], SECOND).await;
    let session = e.surprise().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    let result = done(
        e.grade(&session, answer, first["slot_id"].as_str().unwrap())
            .await
            .unwrap(),
    );
    assert_eq!(result["verdict"], "correct");
    assert_eq!(e.evidence_count(), 1);
    let evidence = e.repo.0.lock().unwrap().evidence[0].1.clone();
    assert_eq!(evidence.evidence.result, domain::EvidenceResult::Pass);
}

#[tokio::test]
async fn the_grader_saw_the_question_the_rubric_and_the_strict_mode() {
    let e = env(vec![grade("partial")], SECOND).await;
    let session = e.surprise().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    e.grade(&session, answer, first["slot_id"].as_str().unwrap())
        .await
        .unwrap();
    let requests = e.requests();
    let context = &requests[0].system.last().unwrap().text;
    assert!(context.contains("Modalità: strict"), "{context}");
    assert!(
        context.contains("Cosa succede a un valore dopo un move?"),
        "{context}"
    );
    assert!(
        context.contains("il valore si sposta"),
        "the answer: {context}"
    );
    assert!(
        context.contains("what "),
        "the rubric comes from the skill: {context}"
    );
}

#[tokio::test]
async fn a_slot_that_is_not_the_open_one_is_refused() {
    let e = env(vec![], SECOND).await;
    let session = e.surprise().await;
    let (_first, answer) = e.ask_and_answer(&session).await;
    for wrong in ["", "not-a-uuid", "00000000-0000-0000-0000-000000000099"] {
        let outcome = e.grade(&session, answer, wrong).await.unwrap();
        assert_eq!(
            outcome,
            ExamOutcome::Refused(ExamRefusal::SlotNotOpen),
            "{wrong}"
        );
    }
    assert_eq!(e.slot().status, SlotStatus::Open);
    assert!(e.requests().is_empty(), "the Grader was not called");

    // The right id in capitals is still the right slot, and a graded slot is closed.
    let e = env(vec![grade("correct")], SECOND).await;
    let session = e.surprise().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    let id = first["slot_id"].as_str().unwrap().to_uppercase();
    assert_eq!(
        done(e.grade(&session, answer, &id).await.unwrap())["verdict"],
        "correct"
    );
    // The same answer again is the retry of a turn: it gets the stored verdict.
    let again = done(e.grade(&session, answer, &id).await.unwrap());
    assert_eq!(again["verdict"], "correct");
    // A graded slot is closed to any other answer.
    e.advance(Span::minutes(1));
    let other = e.say(&session, "Un'altra risposta").await;
    let refused = e.grade(&session, other, &id).await.unwrap();
    assert_eq!(refused, ExamOutcome::Refused(ExamRefusal::SlotNotOpen));
}

#[tokio::test]
async fn a_message_not_written_after_the_question_is_not_an_answer() {
    let e = env(vec![], SECOND).await;
    let session = e.surprise().await;
    // The person wrote first; `next_question` is called in the same turn.
    let message = e.say(&session, "Ciao, volevo chiedere una cosa").await;
    let ExamOutcome::Done(first) = e
        .tools
        .next_question(&e.call(&session, Some(message)))
        .await
        .unwrap()
    else {
        panic!("refused");
    };
    let id = first["slot_id"].as_str().unwrap();
    let outcome = e.grade(&session, message, id).await.unwrap();
    assert_eq!(outcome, ExamOutcome::Refused(ExamRefusal::SlotNotOpen));
    assert_eq!(e.requests().len(), 0);

    // A question nobody asked yet cannot be graded either.
    let e = env(vec![], SECOND).await;
    let session = e.surprise().await;
    let message = e.say(&session, "Una risposta a caso").await;
    let id = e.slot().id.to_string();
    let outcome = e.grade(&session, message, &id).await.unwrap();
    assert_eq!(outcome, ExamOutcome::Refused(ExamRefusal::SlotNotOpen));
}

/// Another grading settled the slot while this one was waiting for the Grader.
pub(crate) fn gate_then(verdict: &str, gate: &Arc<tokio::sync::Notify>) -> Vec<Step> {
    let mut steps = vec![Step::Wait(gate.clone())];
    steps.extend(grade(verdict));
    steps
}

/// As if the evidence write never happened: no row, and the skill back as it was.
pub(crate) fn forget_evidence(e: &Env) {
    let mut s = e.repo.0.lock().unwrap();
    s.evidence.clear();
    for b in &mut s.skill_trees[0].1 {
        for sk in &mut b.skills {
            sk.level = SkillLevel::new(3).unwrap();
            sk.last_demoted_at = None;
            sk.level_changed_at = None;
        }
    }
}

#[tokio::test]
async fn the_evidence_takes_the_id_of_the_answer_message() {
    let e = env(vec![grade("incorrect")], SECOND).await;
    let session = e.surprise().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    e.grade(&session, answer, first["slot_id"].as_str().unwrap())
        .await
        .unwrap();
    let s = e.repo.0.lock().unwrap();
    assert_eq!(s.evidence.len(), 1);
    assert_eq!(s.evidence[0].1.id.as_uuid(), answer.as_uuid());
    assert_ne!(
        s.evidence[0].1.id.as_uuid(),
        s.tutor_slots[0].1.id.as_uuid()
    );
}

#[tokio::test]
async fn a_retried_turn_gets_the_stored_verdict_without_grading_or_evidence_again() {
    let e = env(vec![grade("incorrect")], SECOND).await;
    let session = e.surprise().await;
    let skill = e.slot().plan.skill_key.clone().unwrap();
    let (first, answer) = e.ask_and_answer(&session).await;
    let id = first["slot_id"].as_str().unwrap();
    let one = done(e.grade(&session, answer, id).await.unwrap());
    assert_eq!(one["feedback"], "Manca il perché.");

    let again = done(e.grade(&session, answer, id).await.unwrap());
    assert_eq!(again, one);
    assert_eq!(e.requests().len(), 1, "the Grader was not asked again");
    assert_eq!((e.evidence_count(), e.level_of(skill.as_str())), (1, 2));
    assert_eq!(e.slot().feedback.as_deref(), Some("Manca il perché."));
}

#[tokio::test]
async fn a_graded_slot_that_lost_its_evidence_gets_it_on_the_replay_once() {
    let e = env(vec![grade("incorrect")], SECOND).await;
    let session = e.surprise().await;
    let skill = e.slot().plan.skill_key.clone().unwrap();
    let (first, answer) = e.ask_and_answer(&session).await;
    let id = first["slot_id"].as_str().unwrap();
    e.grade(&session, answer, id).await.unwrap();
    // The crash between the two writes: the slot is graded, the evidence is not
    // there and the skill never moved.
    forget_evidence(&e);
    let again = done(e.grade(&session, answer, id).await.unwrap());
    assert_eq!(again["verdict"], "incorrect");
    assert_eq!((e.evidence_count(), e.level_of(skill.as_str())), (1, 2));
    // Once: a second replay finds it done.
    e.grade(&session, answer, id).await.unwrap();
    assert_eq!((e.evidence_count(), e.level_of(skill.as_str())), (1, 2));
    assert_eq!(e.requests().len(), 1);
}

#[tokio::test]
async fn the_retry_pass_writes_the_evidence_a_graded_slot_lost() {
    let e = env(vec![grade("incorrect")], SECOND).await;
    let session = e.surprise().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    e.grade(&session, answer, first["slot_id"].as_str().unwrap())
        .await
        .unwrap();
    forget_evidence(&e);
    let topic = e.topic().await;
    let settled = e
        .grading
        .retry_pending(USER, &topic, session.id, None, e.grading.deadline())
        .await
        .unwrap();
    assert_eq!(e.evidence_count(), 1);
    assert_eq!(settled.len(), 1);
    // Nothing left to repair.
    let settled = e
        .grading
        .retry_pending(USER, &topic, session.id, None, e.grading.deadline())
        .await
        .unwrap();
    assert!(settled.is_empty());
    assert_eq!(e.evidence_count(), 1);
}

#[tokio::test]
async fn a_loser_of_the_claim_returns_the_stored_verdict_and_writes_no_evidence() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let e = env(vec![gate_then("correct", &gate)], SECOND).await;
    let session = e.surprise().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    let id = first["slot_id"].as_str().unwrap().to_owned();

    let other = async {
        tokio::time::sleep(Duration::from_millis(30)).await;
        // Another grading got there first, with another verdict and words.
        {
            let mut s = e.repo.0.lock().unwrap();
            let slot = &mut s.tutor_slots[0].1;
            slot.question_text = Some("q".into());
            slot.answer_message_id = Some(answer);
            slot.status = SlotStatus::Graded;
            slot.verdict = Some(SlotVerdict::Incorrect);
            slot.feedback = Some("Altro giudizio.".into());
            slot.graded_at = Some(NOW);
        }
        gate.notify_one();
    };
    let (outcome, ()) = tokio::join!(e.grade(&session, answer, &id), other);
    let result = done(outcome.unwrap());
    assert_eq!(result["verdict"], "incorrect");
    assert_eq!(result["feedback"], "Altro giudizio.");
    assert_eq!(e.evidence_count(), 0, "only the winner writes the evidence");
}

#[tokio::test]
async fn a_slot_made_void_while_grading_is_refused_and_gets_no_evidence() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let e = env(vec![gate_then("correct", &gate)], SECOND).await;
    let session = e.surprise().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    let id = first["slot_id"].as_str().unwrap().to_owned();

    let abandon = async {
        tokio::time::sleep(Duration::from_millis(30)).await;
        e.sessions
            .abandon(USER, topic_id(), session.id)
            .await
            .unwrap();
        gate.notify_one();
    };
    let (outcome, ()) = tokio::join!(e.grade(&session, answer, &id), abandon);
    assert_eq!(
        outcome.unwrap(),
        ExamOutcome::Refused(ExamRefusal::SlotNotOpen)
    );
    assert_eq!(e.slot().status, SlotStatus::Void);
    assert_eq!(e.evidence_count(), 0);
}

// ------------------------------------------------------------- pending

#[tokio::test]
async fn a_grader_over_the_budget_leaves_the_slot_pending() {
    let e = env(vec![late()], Duration::from_millis(50)).await;
    let session = e.surprise().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    let result = done(
        e.grade(&session, answer, first["slot_id"].as_str().unwrap())
            .await
            .unwrap(),
    );
    assert_eq!(
        result,
        json!({"verdict": "pending", "reveal": true, "follow_up_allowed": false, "feedback": null})
    );
    let slot = e.slot();
    assert_eq!(slot.status, SlotStatus::Pending);
    assert_eq!(slot.answer_message_id, Some(answer));
    assert!(slot.question_text.is_some());
    assert_eq!(e.evidence_count(), 0);
    // A plain surprise session carries on as a conversation.
    assert_eq!(e.session(session.id).status, TutorSessionStatus::Active);
}

#[tokio::test]
async fn a_failing_grader_leaves_the_slot_pending_too() {
    let e = env(vec![vec![Step::Delta("not json")]], SECOND).await;
    let session = e.surprise().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    let result = done(
        e.grade(&session, answer, first["slot_id"].as_str().unwrap())
            .await
            .unwrap(),
    );
    assert_eq!(result["verdict"], "pending");
    assert_eq!(e.slot().status, SlotStatus::Pending);
}

#[tokio::test]
async fn a_pending_slot_is_graded_again_by_the_retry() {
    let e = env(vec![late(), grade("incorrect")], Duration::from_millis(50)).await;
    let session = e.surprise().await;
    let skill = e.slot().plan.skill_key.clone().unwrap();
    let (first, answer) = e.ask_and_answer(&session).await;
    e.grade(&session, answer, first["slot_id"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(e.slot().status, SlotStatus::Pending);

    // Another turn of the session: a later message, `next_question` retries.
    e.advance(Span::minutes(1));
    let later = e.say(&session, "E poi?").await;
    let topic = e.topic().await;
    let settled = e
        .grading
        .retry_pending(USER, &topic, session.id, Some(later), e.grading.deadline())
        .await
        .unwrap();
    assert_eq!(settled.len(), 1);
    assert_eq!(e.slot().status, SlotStatus::Graded);
    assert_eq!(e.slot().verdict, Some(SlotVerdict::Incorrect));
    assert_eq!(e.evidence_count(), 1);
    assert_eq!(e.level_of(skill.as_str()), 2);
    assert_eq!(
        settled[0]
            .level_change
            .as_ref()
            .map(|c| (c.from.get(), c.to.get())),
        Some((3, 2))
    );
}

#[tokio::test]
async fn a_failed_retry_is_counted_and_the_answer_of_this_turn_is_not_retried() {
    let e = env(vec![late(), late()], Duration::from_millis(50)).await;
    let session = e.surprise().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    e.grade(&session, answer, first["slot_id"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(e.slot().retry_count, 0);
    let topic = e.topic().await;

    // The same turn: the answer was just tried, it is not tried again.
    e.grading
        .retry_pending(USER, &topic, session.id, Some(answer), e.grading.deadline())
        .await
        .unwrap();
    assert_eq!((e.slot().retry_count, e.requests().len()), (0, 1));

    // A later turn: tried again, still late.
    e.grading
        .retry_pending(USER, &topic, session.id, None, e.grading.deadline())
        .await
        .unwrap();
    assert_eq!(
        (e.slot().status, e.slot().retry_count),
        (SlotStatus::Pending, 1)
    );
}

#[tokio::test]
async fn next_question_of_a_later_turn_retries_the_pending_slot() {
    let e = env(vec![late(), grade("correct")], Duration::from_millis(50)).await;
    let session = e.surprise().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    e.grade(&session, answer, first["slot_id"].as_str().unwrap())
        .await
        .unwrap();

    // Same turn: nothing is retried.
    let same = done(
        e.tools
            .next_question(&e.call(&session, Some(answer)))
            .await
            .unwrap(),
    );
    assert_eq!(same["done"], true);
    assert_eq!(e.slot().status, SlotStatus::Pending);
    assert_eq!(same["summary"], json!({"graded": 0, "pending": 1}));

    // A later turn grades it first.
    e.advance(Span::minutes(1));
    let later = e.say(&session, "E poi?").await;
    let result = done(
        e.tools
            .next_question(&e.call(&session, Some(later)))
            .await
            .unwrap(),
    );
    assert_eq!(e.slot().status, SlotStatus::Graded);
    assert_eq!(result["summary"], json!({"graded": 1, "pending": 0}));
}

#[tokio::test]
async fn a_retried_turn_whose_answer_is_pending_stays_pending_without_a_new_attempt() {
    let e = env(vec![late()], Duration::from_millis(50)).await;
    let session = e.surprise().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    let id = first["slot_id"].as_str().unwrap();
    e.grade(&session, answer, id).await.unwrap();

    let again = done(e.grade(&session, answer, id).await.unwrap());
    assert_eq!(again["verdict"], "pending");
    assert_eq!((e.requests().len(), e.slot().retry_count), (1, 0));
}

#[tokio::test]
async fn the_answer_of_the_turn_is_graded_before_the_older_pending_ones() {
    // The first answer is left pending (the Grader is late). The call that
    // grades the second one grades it first, with a Grader that takes a good
    // part of the deadline, and only then retries the first one with what is
    // left, again late: the answer the Tutor waits for is never starved.
    let timeout = Duration::from_millis(300);
    let gate = Arc::new(tokio::sync::Notify::new());
    let e = env(vec![late(), gate_then("correct", &gate), late()], timeout).await;
    let session = e.surprise().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    e.grade(&session, answer, first["slot_id"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(e.slot().status, SlotStatus::Pending);

    // A second question, asked before the second answer.
    let mut second = e.slot();
    second.id = domain::SlotId::new(Uuid::from_u128(0x5107));
    second.position = 1;
    second.status = SlotStatus::Open;
    second.question_text = None;
    second.verdict = None;
    second.answer_message_id = None;
    second.feedback = None;
    second.graded_at = None;
    second.retry_count = 0;
    second.asked_at = Some(*e.clock.0.lock().unwrap());
    domain::TutorSessionRepository::create_slot(e.repo.as_ref(), USER, &second)
        .await
        .unwrap();
    e.advance(Span::minutes(1));
    let answer2 = e.say(&session, "Ecco la seconda risposta.").await;

    let started = std::time::Instant::now();
    let release = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        gate.notify_one();
    };
    let second_id = second.id.to_string();
    let (outcome, ()) = tokio::join!(e.grade(&session, answer2, &second_id), release);
    let result = done(outcome.unwrap());
    assert!(
        started.elapsed() < timeout * 2,
        "one deadline for both: {:?}",
        started.elapsed()
    );
    assert_eq!(result["verdict"], "correct");
    assert_eq!(e.requests().len(), 3, "the second answer went first");
    let slots = e.repo.0.lock().unwrap().tutor_slots.clone();
    let by = |id| slots.iter().find(|(_, s)| s.id == id).unwrap().1.clone();
    // The retry was a real attempt, with the time that was left, and counts.
    let older = by(e.slot().id);
    assert_eq!((older.status, older.retry_count), (SlotStatus::Pending, 1));
    let later = by(second.id);
    assert_eq!((later.status, later.retry_count), (SlotStatus::Graded, 0));
}

#[tokio::test]
async fn a_retry_with_no_time_left_is_not_an_attempt() {
    let e = env(vec![late()], Duration::from_millis(50)).await;
    let session = e.surprise().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    e.grade(&session, answer, first["slot_id"].as_str().unwrap())
        .await
        .unwrap();
    let topic = e.topic().await;
    let spent = tokio::time::Instant::now();
    let settled = e
        .grading
        .retry_pending(USER, &topic, session.id, None, spent)
        .await
        .unwrap();
    assert_eq!(settled.len(), 1);
    assert_eq!((e.slot().retry_count, e.requests().len()), (0, 1));
}

#[tokio::test]
async fn a_slot_with_no_skill_that_is_not_the_integrated_problem_is_not_graded() {
    let e = env(vec![], SECOND).await;
    let session = e.surprise().await;
    let (_first, answer) = e.ask_and_answer(&session).await;
    // `SlotPlan::validate` forbids it; the grading still refuses instead of asking.
    let mut slot = e.slot();
    slot.plan.skill_key = None;
    let topic = e.topic().await;
    let message = ChatRepository::get(e.repo.as_ref(), topic_id(), answer)
        .await
        .unwrap()
        .unwrap();
    let refused = e
        .grading
        .grade_slot(USER, &topic, slot, "q?", &message, e.grading.deadline())
        .await;
    assert!(matches!(refused, Err(crate::AppError::NotImplemented)));
    assert_eq!(e.slot().status, SlotStatus::Open);
    assert_eq!(e.requests().len(), 0);
}

// ------------------------------------------------------------- recheck

#[tokio::test]
async fn a_recheck_session_finishes_with_its_result_and_an_event() {
    let e = env(vec![grade("incorrect")], SECOND).await;
    let session = e.recheck().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    assert_eq!(e.session(session.id).status, TutorSessionStatus::Active);
    let before = e.events.snapshot().len();

    let result = done(
        e.grade(&session, answer, first["slot_id"].as_str().unwrap())
            .await
            .unwrap(),
    );
    assert_eq!(result["verdict"], "incorrect");
    let stored = e.session(session.id);
    assert_eq!(stored.status, TutorSessionStatus::Finished);
    let r = stored.result.unwrap();
    assert_eq!((r.pending_count, r.passed), (0, None));
    assert_eq!(r.level_changes.len(), 1);
    assert_eq!(
        (
            r.level_changes[0].skill_key.as_str(),
            r.level_changes[0].from.get(),
            r.level_changes[0].to.get()
        ),
        ("s0", 3, 2)
    );
    let events: Vec<_> = e.events.snapshot().into_iter().skip(before).collect();
    assert!(
        events.iter().any(|ev| matches!(&ev.payload,
            domain::TopicEventPayload::SessionUpdated(s)
                if s.id == session.id && s.status == TutorSessionStatus::Finished)),
        "{events:?}"
    );
    assert!(stored.finished_at.is_some());
}

#[tokio::test]
async fn a_recheck_with_a_pending_answer_finishes_counting_it() {
    let e = env(vec![late()], Duration::from_millis(50)).await;
    let session = e.recheck().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    let result = done(
        e.grade(&session, answer, first["slot_id"].as_str().unwrap())
            .await
            .unwrap(),
    );
    assert_eq!(result["verdict"], "pending");
    let stored = e.session(session.id);
    assert_eq!(stored.status, TutorSessionStatus::Finished);
    let r = stored.result.unwrap();
    assert_eq!((r.pending_count, r.level_changes.len()), (1, 0));
}

#[tokio::test]
async fn a_pending_recheck_gets_its_result_when_the_slot_is_graded_later() {
    let e = env(vec![late(), grade("incorrect")], Duration::from_millis(50)).await;
    let session = e.recheck().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    e.grade(&session, answer, first["slot_id"].as_str().unwrap())
        .await
        .unwrap();
    let finished = e.session(session.id);
    assert_eq!(finished.status, TutorSessionStatus::Finished);
    assert_eq!(finished.result.as_ref().unwrap().pending_count, 1);
    let before = e.events.snapshot().len();

    // What the tutor_grading job will call: the retry pass, on a closed session.
    let topic = e.topic().await;
    e.grading
        .retry_pending(USER, &topic, session.id, None, e.grading.deadline())
        .await
        .unwrap();
    let stored = e.session(session.id);
    assert_eq!(stored.status, TutorSessionStatus::Finished);
    assert_eq!(stored.finished_at, finished.finished_at);
    let r = stored.result.unwrap();
    assert_eq!((r.pending_count, r.passed), (0, None));
    assert_eq!(r.level_changes.len(), 1);
    let updates: Vec<_> = e
        .events
        .snapshot()
        .into_iter()
        .skip(before)
        .filter(|ev| {
            matches!(&ev.payload,
            domain::TopicEventPayload::SessionUpdated(s)
                if s.id == session.id && s.result.as_ref().is_some_and(|r| r.pending_count == 0))
        })
        .collect();
    assert_eq!(updates.len(), 1, "one session_updated with the new result");

    // Run again: nothing changes, nothing is emitted.
    e.grading
        .retry_pending(USER, &topic, session.id, None, e.grading.deadline())
        .await
        .unwrap();
    assert_eq!(e.events.snapshot().len(), before + 1);
    assert_eq!(e.session(session.id).result.unwrap(), r);
}

#[tokio::test]
async fn the_replay_of_a_recheck_answer_is_served_after_the_session_finished() {
    let e = env(vec![grade("incorrect")], SECOND).await;
    let session = e.recheck().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    let id = first["slot_id"].as_str().unwrap();
    let one = done(e.grade(&session, answer, id).await.unwrap());
    assert_eq!(e.session(session.id).status, TutorSessionStatus::Finished);

    // The turn failed after the tool ran: it is retried on a finished session.
    let again = done(e.grade(&session, answer, id).await.unwrap());
    assert_eq!(again, one);
    assert_eq!((e.requests().len(), e.evidence_count()), (1, 1));
    assert_eq!(e.session(session.id).result.unwrap().level_changes.len(), 1);

    // Any other message gets nothing from a closed session.
    e.advance(Span::minutes(1));
    let other = e.say(&session, "Altro").await;
    assert_eq!(
        e.grade(&session, other, id).await.unwrap(),
        ExamOutcome::Refused(ExamRefusal::SlotNotOpen)
    );
}

#[tokio::test]
async fn a_preparing_assessment_has_no_question_yet() {
    let e = env(vec![], SECOND).await;
    // The preparation job has not stored the problem: nothing to ask yet.
    let session = TutorSession::assessment(
        domain::TutorSessionId::new(Uuid::from_u128(77)),
        topic_id(),
        domain::AssessmentKind::Final,
        None,
        OpenedFrom::NextStep,
        true,
        NOW,
    )
    .unwrap();
    domain::TutorSessionRepository::create_session(e.repo.as_ref(), USER, &session)
        .await
        .unwrap();
    let outcome = e
        .tools
        .next_question(&e.call(&session, None))
        .await
        .unwrap();
    assert_eq!(outcome, ExamOutcome::Refused(ExamRefusal::SlotNotOpen));
}

// ------------------------------------------- recheck and replay, races

/// The recheck session as it was before its slot settled: still `active`,
/// with no result. As after a crash between the verdict and the settling.
fn reopen(e: &Env, id: domain::TutorSessionId) {
    let mut s = e.repo.0.lock().unwrap();
    let row = &mut s
        .tutor_sessions
        .iter_mut()
        .find(|(_, x)| x.id == id)
        .unwrap()
        .1;
    row.status = TutorSessionStatus::Active;
    row.finished_at = None;
    row.result = None;
}

fn changes(session: &TutorSession) -> Vec<(String, u8, u8)> {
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
async fn the_replay_of_a_graded_recheck_answer_restores_the_evidence_and_the_result() {
    let e = env(vec![grade("incorrect")], SECOND).await;
    let session = e.recheck().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    let id = first["slot_id"].as_str().unwrap();
    e.grade(&session, answer, id).await.unwrap();
    assert_eq!(changes(&e.session(session.id)), [("s0".to_owned(), 3, 2)]);

    // The crash: the slot is graded, but neither the evidence nor the
    // settling of the session happened.
    forget_evidence(&e);
    reopen(&e, session.id);
    let again = done(e.grade(&session, answer, id).await.unwrap());
    assert_eq!(again["verdict"], "incorrect");
    assert_eq!((e.evidence_count(), e.level_of("s0")), (1, 2));
    let stored = e.session(session.id);
    assert_eq!(stored.status, TutorSessionStatus::Finished);
    assert_eq!(changes(&stored), [("s0".to_owned(), 3, 2)]);
    assert_eq!(e.requests().len(), 1, "the Grader was not asked again");
}

#[tokio::test]
async fn a_recheck_finished_by_another_call_meanwhile_still_gets_the_level_change() {
    let e = env(vec![grade("incorrect")], SECOND).await;
    let session = e.recheck().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    // Another call settles the session between this one's reads and its
    // write, with a result that does not know of the change.
    let id = session.id;
    e.repo.0.lock().unwrap().before_session_update = Some(Box::new(move |s| {
        let row = &mut s
            .tutor_sessions
            .iter_mut()
            .find(|(_, x)| x.id == id)
            .unwrap()
            .1;
        row.status = TutorSessionStatus::Finished;
        row.finished_at = Some(NOW);
        row.result = Some(domain::SessionResult {
            passed: None,
            level_changes: Vec::new(),
            pending_count: 0,
        });
    }));
    e.grade(&session, answer, first["slot_id"].as_str().unwrap())
        .await
        .unwrap();
    let stored = e.session(session.id);
    assert_eq!(stored.status, TutorSessionStatus::Finished);
    assert_eq!(changes(&stored), [("s0".to_owned(), 3, 2)]);
    assert_eq!(stored.result.as_ref().unwrap().pending_count, 0);
}

#[tokio::test]
async fn the_evidence_of_a_retried_grading_is_dated_by_the_answer() {
    let e = env(vec![late(), grade("incorrect")], Duration::from_millis(50)).await;
    let session = e.surprise().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    e.grade(&session, answer, first["slot_id"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(e.slot().status, SlotStatus::Pending);
    let answered_at = NOW + Span::minutes(1);

    // The retry of a later turn, two hours on: the evidence still says when
    // the person answered.
    e.advance(Span::hours(2));
    e.tools
        .next_question(&e.call(&session, None))
        .await
        .unwrap();
    assert_eq!(e.slot().status, SlotStatus::Graded);
    let s = e.repo.0.lock().unwrap();
    assert_eq!(s.evidence.len(), 1);
    assert_eq!(s.evidence[0].1.evidence.created_at, answered_at);
}
