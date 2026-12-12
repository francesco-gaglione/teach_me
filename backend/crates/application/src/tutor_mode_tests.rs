//! The Tutor turn of a session (`chat.md` §6.3-6.4): the context sections of
//! the mode, the mode check of the tools, `one_per_turn` and `request_lesson`
//! in socratic topics. Fake model, in-memory repositories.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use domain::{
    AssessmentKind, BranchDraft, BranchStatus, MessageStatus, OpenedFrom, Probe, SkillDraft,
    SkillKey, SkillLevel, SkillRepository, SkillTree, SkillsState, Slot, SlotId, SlotKind,
    SlotPlan, TopicState, TutorMode, TutorSession, TutorSessionId, TutorSessionRepository, UserId,
};
use serde_json::json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::chat_tests::{Fixture, SLOW, fixture_with};
use crate::exam_tools::{ExamCall, ExamOutcome, ExamRefusal, ExamResult, ExamTools};
use crate::fakes::{SeqIds, Step};
use crate::mission_tests::tool;
use crate::review_tests::FakeReviews;
use crate::{
    ChatService, ChatSettings, GradeAnswerInput, NextStepService, SkillEvidence, SurpriseChecks,
    TutorPrompts, TutorSessionService,
};

const USER: UserId = UserId::OWNER;

fn key(s: &str) -> SkillKey {
    SkillKey::parse(s).unwrap()
}

/// What the fake exam tools were asked, and what they answer next.
#[derive(Default)]
struct FakeExam {
    calls: Mutex<Vec<(&'static str, ExamCall, Option<GradeAnswerInput>)>>,
    answers: Mutex<Vec<ExamOutcome>>,
}

impl FakeExam {
    fn answer_with(&self, outcome: ExamOutcome) {
        self.answers.lock().unwrap().push(outcome);
    }

    fn next(&self) -> ExamOutcome {
        let mut answers = self.answers.lock().unwrap();
        if answers.is_empty() {
            ExamOutcome::Done(json!({ "done": false }))
        } else {
            answers.remove(0)
        }
    }

    fn names(&self) -> Vec<&'static str> {
        self.calls.lock().unwrap().iter().map(|c| c.0).collect()
    }
}

#[async_trait]
impl ExamTools for FakeExam {
    async fn next_question(&self, call: &ExamCall) -> ExamResult {
        self.calls
            .lock()
            .unwrap()
            .push(("next_question", call.clone(), None));
        Ok(self.next())
    }

    async fn grade_answer(&self, call: &ExamCall, input: GradeAnswerInput) -> ExamResult {
        self.calls
            .lock()
            .unwrap()
            .push(("grade_answer", call.clone(), Some(input)));
        Ok(self.next())
    }
}

struct World {
    f: Fixture,
    sessions: Arc<TutorSessionService>,
    exam: Arc<FakeExam>,
}

/// A confirmed map on the socratic topic: two branches of three skills.
async fn seed_skills(f: &Fixture) {
    let skills = |p: &str| {
        (0..3)
            .map(|i| SkillDraft {
                key: format!("{p}{i}"),
                name: format!("Skill {p}{i}"),
                description: format!("What {p}{i} is"),
            })
            .collect::<Vec<_>>()
    };
    let tree = SkillTree::tree(vec![
        BranchDraft {
            key: "b1".into(),
            name: "Uno".into(),
            skills: skills("s"),
        },
        BranchDraft {
            key: "b2".into(),
            name: "Due".into(),
            skills: skills("t"),
        },
    ])
    .unwrap();
    f.repo
        .replace_tree(USER, f.topic, tree.branches())
        .await
        .unwrap();
    {
        let mut store = f.repo.0.lock().unwrap();
        for branch in &mut store.skill_trees[0].1 {
            for s in &mut branch.skills {
                let level = match s.key.as_str() {
                    "s0" => 2,
                    "s2" => 3,
                    "s1" => 0,
                    _ => 1,
                };
                s.level = SkillLevel::new(level).unwrap();
                s.peak_level = s.level;
            }
        }
        let topic = &mut store.topics[0];
        topic.skills_state = SkillsState::Confirmed;
    }
}

/// Two branches of three skills: `b1` (s0 at level 2, s1 at 0, s2 at 3) and
/// `b2` (t0, t1, t2 at level 1), a confirmed map on the socratic topic.
async fn world(scripts: Vec<Vec<Step>>) -> World {
    let mut f = fixture_with(scripts, SLOW, 4, |llm| llm).await;
    seed_skills(&f).await;
    let recorder = Arc::new(SkillEvidence::new(
        f.repo.clone(),
        f.repo.clone(),
        f.clock.clone(),
        Arc::new(SeqIds::default()),
        Arc::new(crate::DiagnosisHistory::new(
            f.repo.clone(),
            f.repo.clone(),
            f.repo.clone(),
        )),
    ));
    let surprise = Arc::new(SurpriseChecks::new(
        f.repo.clone(),
        f.repo.clone(),
        recorder,
        f.clock.clone(),
    ));
    let sessions = Arc::new(TutorSessionService::new(
        f.repo.clone(),
        f.repo.clone(),
        f.repo.clone(),
        f.repo.clone(),
        f.repo.clone(),
        surprise,
        f.events.clone(),
        f.clock.clone(),
        Arc::new(SeqIds::default()),
        crate::fakes::job_service(&f.repo, f.events.clone(), f.clock.clone()),
    ));
    let lessons = Arc::new(crate::LessonService::new(
        f.repo.clone(),
        f.repo.clone(),
        f.repo.clone(),
        f.repo.clone(),
        f.repo.clone(),
        f.repo.clone(),
        f.jobs.clone(),
        crate::fakes::owner_keys(),
        f.clock.clone(),
    ));
    let next_step = Arc::new(NextStepService::new(
        f.repo.clone(),
        f.repo.clone(),
        Arc::new(FakeReviews::default()),
        f.repo.clone(),
        f.repo.clone(),
        f.clock.clone(),
    ));
    let exam = Arc::new(FakeExam::default());
    f.chat = ChatService::new(
        f.repo.clone(),
        f.repo.clone(),
        f.repo.clone(),
        f.repo.clone(),
        f.events.clone(),
        f.llm.clone(),
        TutorPrompts::embedded(),
        f.clock.clone(),
        Arc::new(SeqIds::default()),
        crate::fakes::owner_keys(),
        ChatSettings {
            flush_interval: SLOW,
            history_token_budget: 8000,
            max_tool_iterations: 4,
        },
    )
    .with_lesson_requests(lessons)
    .with_next_step(next_step)
    .with_sessions(sessions.clone())
    .with_exam_tools(exam.clone());
    World { f, sessions, exam }
}

impl World {
    fn now(&self) -> OffsetDateTime {
        *self.f.clock.0.lock().unwrap()
    }

    async fn open(&self, session: TutorSession) -> TutorSessionId {
        let id = session.id;
        self.f.repo.create_session(USER, &session).await.unwrap();
        id
    }

    fn new_session(&self, mode: TutorMode) -> TutorSession {
        TutorSession::new(
            TutorSessionId::new(Uuid::from_u128(0x5e55)),
            self.f.topic,
            mode,
            OpenedFrom::AskAgent,
            self.now(),
        )
        .unwrap()
    }

    fn diagnostic(&self) -> TutorSession {
        TutorSession::diagnostic(
            TutorSessionId::new(Uuid::from_u128(0x5e55)),
            self.f.topic,
            key("b1"),
            OpenedFrom::NextStep,
            self.now(),
        )
    }

    fn assessment(&self, kind: AssessmentKind) -> TutorSession {
        let branch = (kind == AssessmentKind::Branch).then(|| key("b2"));
        TutorSession::assessment(
            TutorSessionId::new(Uuid::from_u128(0x5e55)),
            self.f.topic,
            kind,
            branch,
            OpenedFrom::NextStep,
            false,
            self.now(),
        )
        .unwrap()
    }

    /// An `open` slot of the session on skill `s0` (none for `integrated`).
    async fn slot(&self, session: TutorSessionId, kind: SlotKind) -> SlotId {
        let integrated = kind == SlotKind::Integrated;
        let plan = SlotPlan {
            kind,
            skill_key: (!integrated).then(|| key("s0")),
            difficulty: (kind == SlotKind::Diagnostic).then_some(domain::Difficulty::Medium),
            probe: Probe::Standard,
            prepared_text: integrated.then(|| "Un problema".to_owned()),
            rubric: (!integrated).then(|| "rubrica".to_owned()),
            rubric_points: if integrated {
                vec!["uno".to_owned(), "due".to_owned()]
            } else {
                Vec::new()
            },
        };
        let id = SlotId::new(Uuid::from_u128(0x510));
        let slot = Slot::new(id, session, 0, plan, self.now()).unwrap();
        self.f.repo.create_slot(USER, &slot).await.unwrap();
        id
    }

    /// What `next_question` does to the open slot, one second after the
    /// messages written so far; the clock moves on so the next message is later.
    async fn ask(&self, session: TutorSessionId) {
        self.f.clock.set(self.now() + time::Duration::seconds(1));
        let mut slot = self.f.repo.open_slot(USER, session).await.unwrap().unwrap();
        slot.mark_asked(self.now()).unwrap();
        self.f.repo.update_slot(USER, &slot).await.unwrap();
        self.f.clock.set(self.now() + time::Duration::seconds(1));
    }

    /// Sends a message and returns the context block of the first request.
    async fn context_of_turn(&self) -> String {
        self.f.turn("ciao").await;
        self.context_of_request(0)
    }

    fn context_of_request(&self, n: usize) -> String {
        self.f.requests()[n].system.last().unwrap().text.clone()
    }

    fn mode_text(mode: TutorMode) -> &'static str {
        TutorPrompts::embedded().modes.text(mode).trim()
    }
}

const SECTION: &str = "\n\n## Modalità della sessione\n";
const MAP: &str = "\n\n## Mappa delle abilità del ramo\n";
const PENDING: &str = "\n\n## Domanda in attesa di risposta\n";

// ------------------------------------------------------------ context

#[tokio::test]
async fn without_a_session_the_context_has_no_mode_sections() {
    let w = world(vec![vec![Step::Delta("ok")]]).await;
    let context = w.context_of_turn().await;
    assert!(!context.contains("## Modalità della sessione"), "{context}");
    assert!(!context.contains("## Mappa"), "{context}");
    assert!(!context.contains("## Domanda in attesa"), "{context}");
}

#[tokio::test]
async fn a_diagnostic_turn_gets_the_mode_the_branch_map_and_the_open_question() {
    let w = world(vec![vec![Step::Delta("ok")]]).await;
    let session = w.open(w.diagnostic()).await;
    let slot = w.slot(session, SlotKind::Diagnostic).await;
    let context = w.context_of_turn().await;
    let expected = format!(
        "{SECTION}diagnostic\n{}{MAP}- s0: livello 2\n- s1: livello 0\n- s2: livello 3{PENDING}Slot: {slot}\nTipo: diagnostic\nAbilità: s0",
        World::mode_text(TutorMode::Diagnostic)
    );
    assert!(context.ends_with(&expected), "{context}");
}

#[tokio::test]
async fn a_diagnostic_turn_without_an_open_question_has_no_pending_section() {
    let w = world(vec![vec![Step::Delta("ok")]]).await;
    w.open(w.diagnostic()).await;
    let context = w.context_of_turn().await;
    assert!(
        context.contains(&format!("{SECTION}diagnostic\n")),
        "{context}"
    );
    assert!(context.contains(MAP), "{context}");
    assert!(!context.contains("## Domanda in attesa"), "{context}");
}

#[tokio::test]
async fn retired_skills_are_not_in_the_map() {
    let w = world(vec![vec![Step::Delta("ok")]]).await;
    w.open(w.diagnostic()).await;
    w.f.repo.0.lock().unwrap().skill_trees[0].1[0].skills[1].status = domain::SkillStatus::Retired;
    let context = w.context_of_turn().await;
    assert!(
        context.ends_with("- s0: livello 2\n- s2: livello 3"),
        "{context}"
    );
}

#[tokio::test]
async fn a_branch_assessment_shows_its_branch_and_a_final_one_every_skill() {
    let w = world(vec![vec![Step::Delta("ok")]]).await;
    let id = w.open(w.assessment(AssessmentKind::Branch)).await;
    let slot = w.slot(id, SlotKind::Branch).await;
    let context = w.context_of_turn().await;
    let expected = format!(
        "{SECTION}assessment\n{}{MAP}- t0: livello 1\n- t1: livello 1\n- t2: livello 1{PENDING}Slot: {slot}\nTipo: branch\nAbilità: s0",
        World::mode_text(TutorMode::Assessment)
    );
    assert!(context.ends_with(&expected), "{context}");

    let w = world(vec![vec![Step::Delta("ok")]]).await;
    let id = w.open(w.assessment(AssessmentKind::Final)).await;
    let slot = w.slot(id, SlotKind::Integrated).await;
    let context = w.context_of_turn().await;
    let expected = format!(
        "{MAP}- s0: livello 2\n- s1: livello 0\n- s2: livello 3\n- t0: livello 1\n- t1: livello 1\n- t2: livello 1{PENDING}Slot: {slot}\nTipo: integrated\nAbilità: nessuna"
    );
    assert!(context.ends_with(&expected), "{context}");
}

#[tokio::test]
async fn a_surprise_question_not_yet_asked_is_not_shown_as_pending() {
    // The slot exists from the start of the session: showing it would make the
    // Tutor grade the person's first message.
    let w = world(vec![
        vec![Step::Delta("Una domanda.")],
        vec![Step::Delta("ok")],
    ])
    .await;
    let id = w.open(w.new_session(TutorMode::Surprise)).await;
    let slot = w.slot(id, SlotKind::Surprise).await;
    let first = w.context_of_turn().await;
    assert!(first.contains(&format!("{SECTION}surprise\n")), "{first}");
    assert!(first.contains(&format!("{MAP}- s0: livello 2")), "{first}");
    assert!(!first.contains("## Domanda in attesa"), "{first}");

    // `next_question` handed the question out: the next message is the answer.
    w.ask(id).await;
    w.f.turn("la risposta").await;
    let second = w.context_of_request(1);
    let expected = format!("{PENDING}Slot: {slot}\nTipo: surprise\nAbilità: s0");
    assert!(second.ends_with(&expected), "{second}");
}

#[tokio::test]
async fn a_message_written_before_the_question_was_handed_out_is_not_its_answer() {
    // A turn whose model call failed after `next_question` is retried: the
    // retry re-reads the session with the question already asked, but the
    // message it answers was written before.
    let w = world(vec![
        vec![Step::Fail(domain::ChatErrorCode::UpstreamFailed)],
        vec![Step::Delta("ok")],
    ])
    .await;
    let id = w.open(w.new_session(TutorMode::Surprise)).await;
    w.slot(id, SlotKind::Surprise).await;
    let sent = w.f.chat.send(USER, w.f.topic, Some("ciao")).await.unwrap();
    w.f.wait_status(sent.assistant.id, MessageStatus::Failed)
        .await;
    w.ask(id).await;

    w.f.chat
        .retry(USER, w.f.topic, sent.assistant.id)
        .await
        .unwrap();
    w.f.wait_status(sent.assistant.id, MessageStatus::Complete)
        .await;
    let context = w.context_of_request(1);
    assert!(
        context.contains(&format!("{SECTION}surprise\n")),
        "{context}"
    );
    assert!(!context.contains("## Domanda in attesa"), "{context}");
}

#[tokio::test]
async fn a_surprise_session_whose_question_is_closed_continues_as_free() {
    let w = world(vec![vec![Step::Delta("ok")]]).await;
    w.open(w.new_session(TutorMode::Surprise)).await;
    // No open slot: it was graded.
    let context = w.context_of_turn().await;
    let expected = format!("{SECTION}free\n{}", World::mode_text(TutorMode::Free));
    assert!(context.ends_with(&expected), "{context}");
}

#[tokio::test]
async fn interview_and_free_sessions_get_their_text_only() {
    for mode in [TutorMode::Interview, TutorMode::Free] {
        let w = world(vec![vec![Step::Delta("ok")]]).await;
        w.open(w.new_session(mode)).await;
        let context = w.context_of_turn().await;
        let expected = format!("{SECTION}{mode}\n{}", World::mode_text(mode));
        assert!(context.ends_with(&expected), "{mode}: {context}");
    }
}

#[tokio::test]
async fn the_sections_are_rendered_once_and_not_refreshed_between_tool_rounds() {
    let w = world(vec![
        vec![tool(
            "save_preference",
            json!({"scope": "global", "text": "esempi"}),
        )],
        vec![Step::Delta("ok")],
    ])
    .await;
    let id = w.open(w.diagnostic()).await;
    w.slot(id, SlotKind::Diagnostic).await;
    w.f.turn("ciao").await;
    // Both rounds of the tool loop carry the very same context block.
    assert_eq!(w.context_of_request(0), w.context_of_request(1));
}

#[tokio::test]
async fn a_retry_after_the_session_closed_gives_the_turn_no_sections() {
    let w = world(vec![
        vec![Step::Fail(domain::ChatErrorCode::UpstreamFailed)],
        vec![Step::Delta("ok")],
    ])
    .await;
    let id = w.open(w.diagnostic()).await;
    let sent = w.f.chat.send(USER, w.f.topic, Some("ciao")).await.unwrap();
    w.f.wait_status(sent.assistant.id, MessageStatus::Failed)
        .await;
    assert!(
        w.context_of_request(0)
            .contains("## Modalità della sessione")
    );
    let mut session = w.f.repo.get_session(USER, id).await.unwrap().unwrap();
    session.abandon(None, w.now()).unwrap();
    w.f.repo.update_session(USER, &session).await.unwrap();

    w.f.chat
        .retry(USER, w.f.topic, sent.assistant.id)
        .await
        .unwrap();
    w.f.wait_status(sent.assistant.id, MessageStatus::Complete)
        .await;
    let context = w.context_of_request(1);
    assert!(!context.contains("## Modalità della sessione"), "{context}");
}

#[tokio::test]
async fn retrying_an_opening_message_whose_session_is_closed_is_refused() {
    let w = world(vec![vec![Step::Fail(
        domain::ChatErrorCode::UpstreamFailed,
    )]])
    .await;
    let session = w.new_session(TutorMode::Surprise);
    w.open(session.clone()).await;
    w.slot(session.id, SlotKind::Surprise).await;
    let opener =
        w.f.chat
            .open_session_turn(USER, w.f.topic, &session)
            .await
            .unwrap();
    w.f.wait_status(opener.id, MessageStatus::Failed).await;
    let mut stored =
        w.f.repo
            .get_session(USER, session.id)
            .await
            .unwrap()
            .unwrap();
    stored.abandon(None, w.now()).unwrap();
    w.f.repo.update_session(USER, &stored).await.unwrap();
    assert!(matches!(
        w.f.chat.retry(USER, w.f.topic, opener.id).await,
        Err(crate::AppError::Conflict(
            crate::ConflictReason::NotRetryable
        ))
    ));
    // Nothing was written: still failed, the model was not asked again.
    assert_eq!(w.f.requests().len(), 1);
    let message = domain::ChatRepository::get(&*w.f.repo, w.f.topic, opener.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(message.status, MessageStatus::Failed);
}

#[test]
fn the_shared_renderer_lays_the_sections_out_as_the_eval_runner_does() {
    let prompts = TutorPrompts::embedded();
    let sections = crate::ModeSections {
        mode: TutorMode::Diagnostic,
        skill_map: Some("- ownership: livello 1\n- borrowing: livello 0\n".to_owned()),
        pending: Some(crate::render_pending_slot(
            "d1",
            "diagnostic",
            Some("ownership"),
            Some("Che  cosa\nsuccede?"),
        )),
    };
    assert_eq!(
        crate::append_mode_sections(&prompts, "CTX", &sections),
        format!(
            "CTX\n\n## Modalità della sessione\ndiagnostic\n{}\n\n## Mappa delle abilità del ramo\n- ownership: livello 1\n- borrowing: livello 0\n\n## Domanda in attesa di risposta\nSlot: d1\nTipo: diagnostic\nAbilità: ownership\nDomanda posta: Che cosa succede?",
            prompts.modes.diagnostic.trim()
        )
    );
}

// ------------------------------------------------------ the mode check

fn is_refusal(result: &(String, bool), tool: &str) -> bool {
    result.1 && result.0.contains(tool) && result.0.contains("non si usa in questa modalità")
}

#[tokio::test]
async fn the_exam_tools_are_refused_without_a_session_and_nothing_runs() {
    let w = world(vec![
        vec![
            tool("next_question", json!({})),
            tool(
                "grade_answer",
                json!({"slot_id": "x", "question_text": "q"}),
            ),
        ],
        vec![Step::Delta("ok")],
    ])
    .await;
    w.f.turn("interrogami").await;
    let results = w.f.results_of_request(1);
    assert_eq!(results.len(), 2);
    assert!(is_refusal(&results[0], "next_question"), "{results:?}");
    assert!(is_refusal(&results[1], "grade_answer"), "{results:?}");
    assert_eq!(w.exam.names().len(), 0);
}

#[tokio::test]
async fn a_refused_exam_tool_does_not_spend_one_per_turn() {
    let w = world(vec![
        vec![tool("next_question", json!({}))],
        vec![tool("next_question", json!({}))],
        vec![Step::Delta("ok")],
    ])
    .await;
    w.f.turn("interrogami").await;
    for n in [1, 2] {
        let results = w.f.results_of_request(n);
        assert!(is_refusal(&results[0], "next_question"), "{results:?}");
    }
}

#[tokio::test]
async fn a_mode_admits_only_its_tools() {
    // (mode, tool, input, refused)
    let mission = json!({
        "why": "Mantenere un servizio in Rust",
        "starting_point": "Kotlin da tre anni",
        "success_criteria": ["Modifico un servizio axum"],
        "constraints": [],
        "out_of_scope": []
    });
    let cases = [
        (TutorMode::Free, "next_question", json!({}), true),
        (
            TutorMode::Free,
            "grade_answer",
            json!({"slot_id": "x", "question_text": "q"}),
            true,
        ),
        (TutorMode::Free, "save_mission_draft", mission.clone(), true),
        (
            TutorMode::Free,
            "save_preference",
            json!({"scope": "global", "text": "esempi"}),
            false,
        ),
        (TutorMode::Interview, "next_question", json!({}), true),
        (
            TutorMode::Interview,
            "save_preference",
            json!({"scope": "global", "text": "esempi"}),
            false,
        ),
        (TutorMode::Surprise, "request_lesson", json!({}), true),
        (
            TutorMode::Surprise,
            "propose_mission_change",
            mission.clone(),
            true,
        ),
        (TutorMode::Surprise, "save_mission_draft", mission, true),
        (
            TutorMode::Surprise,
            "save_preference",
            json!({"scope": "global", "text": "esempi"}),
            false,
        ),
    ];
    for (mode, name, input, refused) in cases {
        let name: &'static str = name;
        let w = world(vec![vec![tool(name, input)], vec![Step::Delta("ok")]]).await;
        let id = w.open(w.new_session(mode)).await;
        if mode == TutorMode::Surprise {
            w.slot(id, SlotKind::Surprise).await;
        }
        w.f.turn("ciao").await;
        let results = w.f.results_of_request(1);
        assert_eq!(
            is_refusal(&results[0], name),
            refused,
            "{mode} {name}: {results:?}"
        );
    }
}

#[tokio::test]
async fn the_tools_of_every_mode_are_offered_in_every_mode() {
    let names = |w: &World| -> Vec<String> {
        w.f.requests()[0]
            .tools
            .iter()
            .map(|t| match t {
                domain::llm::ToolDef::Function { name, .. } => name.clone(),
                other => format!("{other:?}"),
            })
            .collect()
    };
    let w = world(vec![vec![Step::Delta("ok")]]).await;
    w.f.turn("ciao").await;
    let without = names(&w);
    assert_eq!(without.len(), 6, "{without:?}");

    let w = world(vec![vec![Step::Delta("ok")]]).await;
    w.open(w.new_session(TutorMode::Free)).await;
    w.f.turn("ciao").await;
    assert_eq!(names(&w), without);
}

// ------------------------------------------------------ one_per_turn

async fn diagnostic_world(scripts: Vec<Vec<Step>>) -> (World, SlotId) {
    let w = world(scripts).await;
    let id = w.open(w.diagnostic()).await;
    let slot = w.slot(id, SlotKind::Diagnostic).await;
    (w, slot)
}

fn grade() -> Step {
    tool(
        "grade_answer",
        json!({"slot_id": "s", "question_text": "Che cos'è un move?"}),
    )
}

#[tokio::test]
async fn an_exam_tool_runs_once_and_the_second_call_is_one_per_turn() {
    let (w, _) = diagnostic_world(vec![
        vec![
            tool("next_question", json!({})),
            tool("next_question", json!({})),
        ],
        vec![Step::Delta("ok")],
    ])
    .await;
    w.exam
        .answer_with(ExamOutcome::Done(json!({"slot_id": "a"})));
    w.f.turn("pronto").await;
    let results = w.f.results_of_request(1);
    assert_eq!(results[0], (json!({"slot_id": "a"}).to_string(), false));
    assert!(
        results[1].1 && results[1].0.contains("già usato next_question"),
        "{results:?}"
    );
    assert_eq!(w.exam.names(), vec!["next_question"]);
}

#[tokio::test]
async fn grade_answer_and_next_question_have_their_own_count() {
    let (w, _) = diagnostic_world(vec![
        vec![grade(), tool("next_question", json!({}))],
        vec![Step::Delta("ok")],
    ])
    .await;
    w.f.turn("la risposta").await;
    assert_eq!(w.exam.names(), vec!["grade_answer", "next_question"]);
    assert!(w.f.results_of_request(1).iter().all(|r| !r.1));
}

#[tokio::test]
async fn invalid_input_does_not_spend_one_per_turn() {
    let (w, _) = diagnostic_world(vec![
        vec![
            tool("grade_answer", json!({"slot_id": "s"})),
            tool("next_question", json!({"extra": 1})),
            grade(),
            tool("next_question", json!({})),
        ],
        vec![Step::Delta("ok")],
    ])
    .await;
    w.f.turn("la risposta").await;
    let results = w.f.results_of_request(1);
    assert!(
        results[0].1 && results[0].0.contains("question_text"),
        "{results:?}"
    );
    assert!(
        results[1].1 && results[1].0.contains("extra"),
        "{results:?}"
    );
    assert!(!results[2].1 && !results[3].1, "{results:?}");
    assert_eq!(w.exam.names(), vec!["grade_answer", "next_question"]);
}

#[tokio::test]
async fn a_blank_question_text_is_invalid_input_and_spends_nothing() {
    let (w, _) = diagnostic_world(vec![
        vec![
            tool(
                "grade_answer",
                json!({"slot_id": "s", "question_text": "  \n "}),
            ),
            grade(),
        ],
        vec![Step::Delta("ok")],
    ])
    .await;
    w.f.turn("la risposta").await;
    let results = w.f.results_of_request(1);
    assert!(
        results[0].1 && results[0].0.contains("question_text"),
        "{results:?}"
    );
    assert!(!results[1].1, "{results:?}");
    assert_eq!(w.exam.names(), vec!["grade_answer"]);
}

#[tokio::test]
async fn a_call_the_exam_tools_refuse_still_spends_one_per_turn() {
    let (w, _) = diagnostic_world(vec![vec![grade(), grade()], vec![Step::Delta("ok")]]).await;
    w.exam
        .answer_with(ExamOutcome::Refused(ExamRefusal::SlotNotOpen));
    w.f.turn("la risposta").await;
    let results = w.f.results_of_request(1);
    assert!(
        results[0].1 && results[0].0.contains("Non c'è una domanda aperta"),
        "{results:?}"
    );
    assert!(
        results[1].1 && results[1].0.contains("già usato grade_answer"),
        "{results:?}"
    );
    assert_eq!(w.exam.names().len(), 1);
}

#[tokio::test]
async fn refusals_of_the_exam_tools_use_the_texts_of_tool_results() {
    for (refusal, text) in [
        (ExamRefusal::NotNextStep, "il percorso non prevede"),
        (
            ExamRefusal::SkillsNotConfirmed,
            "non sono ancora confermate",
        ),
        (ExamRefusal::InternalError, "Errore interno"),
    ] {
        let (w, _) = diagnostic_world(vec![
            vec![tool("next_question", json!({}))],
            vec![Step::Delta("ok")],
        ])
        .await;
        w.exam.answer_with(ExamOutcome::Refused(refusal));
        w.f.turn("pronto").await;
        let results = w.f.results_of_request(1);
        assert!(results[0].1 && results[0].0.contains(text), "{results:?}");
    }
}

#[tokio::test]
async fn the_exam_tools_get_the_session_the_user_and_the_answer_message() {
    let (w, _) = diagnostic_world(vec![vec![grade()], vec![Step::Delta("ok")]]).await;
    let sent =
        w.f.chat
            .send(USER, w.f.topic, Some("la risposta"))
            .await
            .unwrap();
    w.f.wait_status(sent.assistant.id, MessageStatus::Complete)
        .await;
    let calls = w.exam.calls.lock().unwrap();
    let (name, call, input) = &calls[0];
    assert_eq!(*name, "grade_answer");
    assert_eq!(call.user, USER);
    assert_eq!(call.topic_id, w.f.topic);
    assert_eq!(call.session.mode, TutorMode::Diagnostic);
    assert_eq!(call.answer, Some(sent.user.id));
    assert_eq!(
        input.as_ref().unwrap(),
        &GradeAnswerInput {
            slot_id: "s".into(),
            question_text: "Che cos'è un move?".into()
        }
    );
}

#[tokio::test]
async fn without_the_implementation_the_exam_tools_answer_internal_error() {
    let mut w = world(vec![
        vec![tool("next_question", json!({}))],
        vec![Step::Delta("ok")],
    ])
    .await;
    // A chat wired as production is until stage 4: the stub.
    w.f.chat = ChatService::new(
        w.f.repo.clone(),
        w.f.repo.clone(),
        w.f.repo.clone(),
        w.f.repo.clone(),
        w.f.events.clone(),
        w.f.llm.clone(),
        TutorPrompts::embedded(),
        w.f.clock.clone(),
        Arc::new(SeqIds::default()),
        crate::fakes::owner_keys(),
        ChatSettings::default(),
    )
    .with_sessions(w.sessions.clone());
    w.open(w.diagnostic()).await;
    w.f.turn("pronto").await;
    let results = w.f.results_of_request(1);
    assert!(
        results[0].1 && results[0].0.contains("Errore interno"),
        "{results:?}"
    );
}

// ------------------------------------------------ replay of a graded answer

impl World {
    /// The open slot of the session graded by the answer `answer`, as
    /// `grade_answer` leaves it, with its question handed out before.
    async fn grade_slot_with(&self, session: TutorSessionId, answer: domain::MessageId) -> SlotId {
        self.ask(session).await;
        let mut slot = self.f.repo.open_slot(USER, session).await.unwrap().unwrap();
        slot.grade(
            "Che cos'è un move?".to_owned(),
            answer,
            domain::SlotVerdict::Correct,
            Some("Bene.".to_owned()),
            self.now(),
        )
        .unwrap();
        self.f.repo.update_slot(USER, &slot).await.unwrap();
        slot.id
    }
}

fn message(n: u128) -> domain::MessageId {
    domain::MessageId::new(Uuid::from_u128(n))
}

#[tokio::test]
async fn the_turn_of_a_graded_answer_stays_in_surprise_and_shows_its_slot() {
    let w = world(vec![]).await;
    let id = w.open(w.new_session(TutorMode::Surprise)).await;
    w.slot(id, SlotKind::Surprise).await;
    let slot = w.grade_slot_with(id, message(0xa1)).await;

    let replay = w
        .sessions
        .turn_view(USER, id, Some(message(0xa1)))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(replay.mode, TutorMode::Surprise);
    let pending = replay.sections(true).pending.unwrap();
    assert!(
        pending.contains(&format!("Slot: {slot}")) && pending.contains("Domanda posta"),
        "{pending}"
    );
    // Any other message of the session continues as a conversation.
    for other in [Some(message(0xa2)), None] {
        let view = w
            .sessions
            .turn_view(USER, id, other)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(view.mode, TutorMode::Free);
        assert!(view.sections(true).pending.is_none());
    }
}

#[tokio::test]
async fn the_replay_of_a_finished_recheck_is_admitted_and_nothing_else_is() {
    let w = world(vec![]).await;
    let session = w.new_session(TutorMode::Surprise).for_recheck().unwrap();
    let id = w.open(session).await;
    w.slot(id, SlotKind::Surprise).await;
    w.grade_slot_with(id, message(0xa1)).await;
    w.sessions
        .finish_with(
            USER,
            id,
            domain::SessionResult {
                passed: None,
                level_changes: Vec::new(),
                pending_count: 0,
            },
        )
        .await
        .unwrap();

    let replay = w
        .sessions
        .turn_view(USER, id, Some(message(0xa1)))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(replay.mode, TutorMode::Surprise);
    assert!(
        w.sessions
            .turn_view(USER, id, Some(message(0xa2)))
            .await
            .unwrap()
            .is_none()
    );
}

// -------------------------------------------- request_lesson, socratic

impl World {
    fn lesson_jobs(&self) -> usize {
        self.f
            .repo
            .0
            .lock()
            .unwrap()
            .jobs
            .iter()
            .filter(|j| j.kind == domain::JobKind::LessonGeneration)
            .count()
    }

    fn ready(&self) {
        self.f.repo.0.lock().unwrap().topics[0].state = TopicState::Ready;
    }
}

#[tokio::test]
async fn request_lesson_needs_a_confirmed_map_in_a_socratic_topic() {
    let w = world(vec![
        vec![tool("request_lesson", json!({}))],
        vec![Step::Delta("ok")],
    ])
    .await;
    w.ready();
    w.f.repo.0.lock().unwrap().topics[0].skills_state = SkillsState::None;
    w.f.turn("una lezione").await;
    let results = w.f.results_of_request(1);
    assert!(
        results[0].1 && results[0].0.contains("non sono ancora confermate"),
        "{results:?}"
    );
    assert_eq!(w.lesson_jobs(), 0);
}

#[tokio::test]
async fn request_lesson_needs_the_next_step_to_be_a_lesson_in_a_socratic_topic() {
    let w = world(vec![
        vec![tool("request_lesson", json!({}))],
        vec![Step::Delta("ok")],
    ])
    .await;
    w.ready();
    // Confirmed map, branches not started: the next step is not a lesson.
    for b in &mut w.f.repo.0.lock().unwrap().skill_trees[0].1 {
        b.status = BranchStatus::NotStarted;
    }
    w.f.turn("una lezione").await;
    let results = w.f.results_of_request(1);
    assert!(
        results[0].1 && results[0].0.contains("non è una lezione"),
        "{results:?}"
    );
    assert_eq!(w.lesson_jobs(), 0);
}

#[tokio::test]
async fn request_lesson_with_no_active_skill_is_the_not_next_step_refusal() {
    let w = world(vec![
        vec![tool("request_lesson", json!({}))],
        vec![Step::Delta("ok")],
    ])
    .await;
    w.ready();
    for b in &mut w.f.repo.0.lock().unwrap().skill_trees[0].1 {
        for s in &mut b.skills {
            s.status = domain::SkillStatus::Retired;
        }
    }
    w.f.turn("una lezione").await;
    let results = w.f.results_of_request(1);
    assert!(
        results[0].1 && results[0].0.contains("non è una lezione"),
        "{results:?}"
    );
    assert_eq!(w.lesson_jobs(), 0);
}

#[tokio::test]
async fn request_lesson_queues_the_job_when_the_step_is_a_lesson() {
    let w = world(vec![
        vec![tool("request_lesson", json!({}))],
        vec![Step::Delta("ok")],
    ])
    .await;
    w.ready();
    for b in &mut w.f.repo.0.lock().unwrap().skill_trees[0].1 {
        b.status = BranchStatus::Learning;
    }
    w.f.turn("una lezione").await;
    let results = w.f.results_of_request(1);
    assert!(!results[0].1, "{results:?}");
    assert_eq!(w.lesson_jobs(), 1);
}

// ------------------------------------------------------------ opening turn

mod opening {
    use super::*;
    use domain::llm::{MessageRole as R, Part};
    use domain::{ChatMessage, ChatRepository, MessageId, MessageText};

    use crate::error::{AppError, ConflictReason};

    fn kickoff() -> String {
        TutorPrompts::embedded().opening.trim().to_owned()
    }

    /// Role and text of the messages the model was sent in request `n`.
    fn sent(w: &World, n: usize) -> Vec<(R, String)> {
        w.f.requests()[n]
            .messages
            .iter()
            .map(|m| match &m.parts[0] {
                Part::Text(t) => (m.role, t.clone()),
                other => panic!("{other:?}"),
            })
            .collect()
    }

    fn stored_count(w: &World) -> usize {
        w.f.repo.0.lock().unwrap().messages.len()
    }

    async fn surprise(w: &World) -> (TutorSession, SlotId) {
        let session = w.new_session(TutorMode::Surprise);
        w.open(session.clone()).await;
        let slot = w.slot(session.id, SlotKind::Surprise).await;
        (session, slot)
    }

    #[tokio::test]
    async fn the_opening_turn_stores_one_assistant_message_and_asks_with_the_kickoff() {
        let w = world(vec![vec![Step::Delta("Una domanda.")]]).await;
        let (session, _) = surprise(&w).await;
        let opener =
            w.f.chat
                .open_session_turn(USER, w.f.topic, &session)
                .await
                .unwrap();
        assert_eq!(opener.session_id, Some(session.id));
        let done = w.f.wait_status(opener.id, MessageStatus::Complete).await;
        assert_eq!(done.text(), "Una domanda.");
        assert_eq!(stored_count(&w), 1, "no user message is written");
        assert_eq!(w.f.kinds()[0], "created:assistant");
        // The request ends with the kickoff, which is not stored.
        assert_eq!(sent(&w, 0), [(R::User, kickoff())]);
        // No answer yet: the question is not shown as pending.
        let context = w.context_of_request(0);
        assert!(
            context.contains(&format!("{SECTION}surprise\n")),
            "{context}"
        );
        assert!(!context.contains("## Domanda in attesa"), "{context}");
    }

    #[tokio::test]
    async fn older_chat_history_stays_and_the_kickoff_sits_right_before_the_opener() {
        let w = world(vec![vec![Step::Delta("Una domanda.")]]).await;
        let (session, _) = surprise(&w).await;
        // A message of an earlier session, written after the question was
        // handed out (a retry of the opener): it is not the answer.
        w.ask(session.id).await;
        let at = w.now() + time::Duration::seconds(10);
        let mut old_user = ChatMessage::user(
            MessageId::new(Uuid::from_u128(0xa1)),
            w.f.topic,
            MessageText::parse("vecchia domanda").unwrap(),
            at,
        );
        old_user.updated_at = at;
        let mut old_reply =
            ChatMessage::assistant_streaming(MessageId::new(Uuid::from_u128(0xa2)), w.f.topic, at);
        old_reply.append_text("vecchia risposta", at);
        old_reply.complete(at).unwrap();
        w.f.repo.insert_turn(&old_user, &old_reply).await.unwrap();
        w.f.repo.save(&old_reply).await.unwrap();
        w.f.clock.set(at + time::Duration::seconds(10));

        let opener =
            w.f.chat
                .open_session_turn(USER, w.f.topic, &session)
                .await
                .unwrap();
        w.f.wait_status(opener.id, MessageStatus::Complete).await;
        assert_eq!(
            sent(&w, 0),
            [
                (R::User, "vecchia domanda".to_owned()),
                (R::Assistant, "vecchia risposta".to_owned()),
                (R::User, kickoff()),
            ]
        );
        let context = w.context_of_request(0);
        assert!(!context.contains("## Domanda in attesa"), "{context}");
    }

    #[tokio::test]
    async fn the_answer_turn_keeps_the_kickoff_and_the_question() {
        let w = world(vec![
            vec![Step::Delta("Una domanda.")],
            vec![Step::Delta("ok")],
        ])
        .await;
        let (session, slot) = surprise(&w).await;
        let opener =
            w.f.chat
                .open_session_turn(USER, w.f.topic, &session)
                .await
                .unwrap();
        w.f.wait_status(opener.id, MessageStatus::Complete).await;
        w.ask(session.id).await;
        w.f.turn("la risposta").await;
        assert_eq!(
            sent(&w, 1),
            [
                (R::User, kickoff()),
                (R::Assistant, "Una domanda.".to_owned()),
                (R::User, "la risposta".to_owned()),
            ]
        );
        // The message is the answer of the question that was asked.
        let context = w.context_of_request(1);
        assert!(context.contains(&format!("Slot: {slot}")), "{context}");
    }

    #[tokio::test]
    async fn a_failed_opener_is_retried_with_the_same_id_and_the_same_kickoff() {
        let w = world(vec![
            vec![Step::Fail(domain::ChatErrorCode::UpstreamFailed)],
            vec![Step::Delta("Una domanda.")],
        ])
        .await;
        let (session, _) = surprise(&w).await;
        // The first attempt handed the question out before failing.
        let opener =
            w.f.chat
                .open_session_turn(USER, w.f.topic, &session)
                .await
                .unwrap();
        w.f.wait_status(opener.id, MessageStatus::Failed).await;
        w.ask(session.id).await;

        let again = w.f.chat.retry(USER, w.f.topic, opener.id).await.unwrap();
        assert_eq!(again.id, opener.id);
        let done = w.f.wait_status(opener.id, MessageStatus::Complete).await;
        assert_eq!(done.text(), "Una domanda.");
        assert_eq!(stored_count(&w), 1);
        assert_eq!(sent(&w, 1), [(R::User, kickoff())]);
        // Asked already, but nobody answered: still not a pending question.
        let context = w.context_of_request(1);
        assert!(!context.contains("## Domanda in attesa"), "{context}");
        // `next_question` hands out the same slot again.
        let open = w.f.repo.open_slot(USER, session.id).await.unwrap().unwrap();
        assert!(open.asked_at.is_some());
    }

    #[tokio::test]
    async fn a_message_after_an_opener_that_failed_once_asked_is_not_an_answer() {
        // The opener called `next_question` and then its stream failed: the
        // question was handed out but the person never saw it.
        let w = world(vec![
            vec![Step::Fail(domain::ChatErrorCode::UpstreamFailed)],
            vec![Step::Delta("ok")],
        ])
        .await;
        let (session, _) = surprise(&w).await;
        let opener =
            w.f.chat
                .open_session_turn(USER, w.f.topic, &session)
                .await
                .unwrap();
        w.f.wait_status(opener.id, MessageStatus::Failed).await;
        w.ask(session.id).await;

        w.f.turn("ciao").await;
        let context = w.context_of_request(1);
        assert!(!context.contains("## Domanda in attesa"), "{context}");
    }

    #[tokio::test]
    async fn nothing_is_stored_without_a_key_or_during_a_turn() {
        let w = world(vec![vec![Step::Delta("ok")]]).await;
        let (session, _) = surprise(&w).await;

        // Another turn is streaming.
        let user = ChatMessage::user(
            MessageId::new(Uuid::from_u128(0xb1)),
            w.f.topic,
            MessageText::parse("ciao").unwrap(),
            w.now(),
        );
        let streaming = ChatMessage::assistant_streaming(
            MessageId::new(Uuid::from_u128(0xb2)),
            w.f.topic,
            w.now(),
        );
        w.f.repo.insert_turn(&user, &streaming).await.unwrap();
        let before = stored_count(&w);
        assert!(matches!(
            w.f.chat.open_session_turn(USER, w.f.topic, &session).await,
            Err(AppError::Conflict(ConflictReason::TurnInProgress))
        ));
        assert!(matches!(
            w.f.chat.check_can_open_session_turn(USER, w.f.topic).await,
            Err(AppError::Conflict(ConflictReason::TurnInProgress))
        ));
        // The repository settles a race the pre-check missed.
        let racing = ChatMessage::assistant_streaming(
            MessageId::new(Uuid::from_u128(0xb3)),
            w.f.topic,
            w.now(),
        );
        assert!(matches!(
            w.f.repo.insert_message(&racing).await,
            Err(domain::RepositoryError::Conflict)
        ));
        assert_eq!(stored_count(&w), before);

        // No key.
        let users = crate::fakes::MemUsers::with_owner();
        let no_key = ChatService::new(
            w.f.repo.clone(),
            w.f.repo.clone(),
            w.f.repo.clone(),
            w.f.repo.clone(),
            w.f.events.clone(),
            w.f.llm.clone(),
            TutorPrompts::embedded(),
            w.f.clock.clone(),
            Arc::new(SeqIds::default()),
            Arc::new(crate::LlmKeys::new(
                users,
                Arc::new(crate::fakes::FakeCipher),
            )),
            ChatSettings::default(),
        );
        assert!(matches!(
            no_key.open_session_turn(USER, w.f.topic, &session).await,
            Err(AppError::LlmKeyMissing)
        ));
        assert!(matches!(
            no_key.check_can_open_session_turn(USER, w.f.topic).await,
            Err(AppError::LlmKeyMissing)
        ));
        assert_eq!(stored_count(&w), before);
    }
}
