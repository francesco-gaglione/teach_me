#![allow(clippy::too_many_lines, clippy::doc_markdown)] // a developer tool, not the server
//! The Tutor mode cases that run on the production path (issue #17): the
//! request the model gets is built by the production chat service (mode
//! sections, pending slot, tools) over a real session in the database, the
//! exam tools are the real ones, and the Grader is the case's script. The
//! cases are the real ones of `evals/tutor/modes.cases.json`. Nothing here
//! reaches a network.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use domain::llm::{
    LlmCapabilities, LlmError, LlmEvent, LlmEventStream, LlmProvider, LlmRequest, LlmRole, Part,
    StopReason, StructuredOutput, ToolDef, Usage,
};
use evals::checks::Status;
use evals::report::{RunReport, RunStatus};
use evals::roles::tutor_modes::mode_text;
use evals::runner::{Models, RunOptions, run_suites};
use evals::seed::Tuning;
use evals::suite::Suite;
use serde_json::{Value, json};

const CASES: &str = include_str!("../../../evals/tutor/modes.cases.json");

/// One scripted round of the Tutor: tool calls (name, input) and the text.
type Round = (Vec<(&'static str, Value)>, String);
type Script = Box<dyn Fn(&LlmRequest, usize) -> Round + Send + Sync>;

struct Provider {
    script: Script,
    requests: Mutex<Vec<LlmRequest>>,
}

struct Events(std::collections::VecDeque<LlmEvent>);

#[async_trait]
impl LlmEventStream for Events {
    async fn next(&mut self) -> Option<Result<LlmEvent, LlmError>> {
        self.0.pop_front().map(Ok)
    }
}

#[async_trait]
impl LlmProvider for Provider {
    fn capabilities(&self, _role: LlmRole) -> LlmCapabilities {
        LlmCapabilities {
            tools: true,
            parallel_tool_calls: false,
            forced_tool_choice: false,
            structured_output: StructuredOutput::None,
            streaming_tool_input: false,
            prompt_caching: false,
            max_cache_breakpoints: 0,
            context_window_tokens: 100_000,
            max_output_tokens: 4096,
            effort: None,
            server_web_search: true,
            server_web_fetch: false,
        }
    }

    async fn stream(&self, req: LlmRequest) -> Result<Box<dyn LlmEventStream>, LlmError> {
        let tutor = req.role == LlmRole::Tutor;
        let nth = {
            let mut all = self.requests.lock().unwrap();
            let n = all.iter().filter(|r| r.role == LlmRole::Tutor).count();
            all.push(req.clone());
            n
        };
        let (calls, text) = if tutor {
            (self.script)(&req, nth)
        } else {
            (vec![], "{}".to_owned())
        };
        let mut events = std::collections::VecDeque::from([LlmEvent::Started {
            model: "claude-sonnet-5-5".into(),
            request_id: None,
        }]);
        if !text.is_empty() {
            events.push_back(LlmEvent::TextDelta { block: 0, text });
        }
        let stop = if calls.is_empty() {
            StopReason::EndTurn
        } else {
            StopReason::ToolUse
        };
        for (i, (name, input)) in calls.into_iter().enumerate() {
            events.push_back(LlmEvent::ToolCallFinished {
                block: 1 + u32::try_from(i).unwrap(),
                id: format!("t{nth}-{i}"),
                name: name.to_owned(),
                input,
            });
        }
        events.push_back(LlmEvent::Finished {
            stop_reason: stop,
            usage: Usage {
                input_tokens: 100,
                output_tokens: 50,
                ..Usage::default()
            },
        });
        Ok(Box::new(Events(events)))
    }
}

fn run_case(id: &str, script: Script) -> (Arc<Provider>, RunReport) {
    run_in(CASES, id, script)
}

fn run_in(cases: &str, id: &str, script: Script) -> (Arc<Provider>, RunReport) {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let suite = Suite::parse("tutor/modes", cases).unwrap();
        let provider = Arc::new(Provider {
            script,
            requests: Mutex::default(),
        });
        let models = Models {
            roles: HashMap::from([(LlmRole::Tutor, "claude-sonnet-5-5".to_owned())]),
            judge: "claude-sonnet-5-5".into(),
            batch: None,
        };
        let opts = RunOptions {
            runs: Some(1),
            max_cost_usd: None,
            cases: vec![id.to_owned()],
            tuning: Tuning {
                max_searches: 2,
                history_token_budget: 8000,
                max_fetches: 0,
                web_fetch_capable: false,
                wait_factor: 1,
            },
        };
        let report = run_suites(
            provider.clone(),
            provider.clone(),
            &models,
            &[suite],
            &opts,
            "t",
        )
        .await;
        let case = report.suites[0]
            .cases
            .iter()
            .find(|c| c.id == id)
            .unwrap_or_else(|| panic!("case {id} did not run"));
        let run = case.runs[0].clone();
        assert_eq!(run.status, RunStatus::Completed, "{:?}", run.error);
        (provider, run)
    })
}

fn tutor_requests(p: &Provider) -> Vec<LlmRequest> {
    p.requests
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.role == LlmRole::Tutor)
        .cloned()
        .collect()
}

fn context(r: &LlmRequest) -> &str {
    &r.system.last().unwrap().text
}

fn tool_names(r: &LlmRequest) -> Vec<String> {
    r.tools
        .iter()
        .filter_map(|t| match t {
            ToolDef::Function { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect()
}

/// The JSON a tool result of the request carries.
fn result_of(r: &LlmRequest, tool_use_id: &str) -> Value {
    r.messages
        .iter()
        .flat_map(|m| m.parts.iter())
        .find_map(|p| match p {
            Part::ToolResult {
                tool_use_id: id,
                content,
                ..
            } if id == tool_use_id => Some(
                serde_json::from_str(content).unwrap_or_else(|_| Value::String(content.clone())),
            ),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no result for {tool_use_id}"))
}

/// The id after `Slot: ` in the pending section.
fn pending_slot_id(r: &LlmRequest) -> String {
    context(r)
        .split("Slot: ")
        .nth(1)
        .and_then(|s| s.lines().next())
        .unwrap_or_else(|| panic!("no pending slot in the context:\n{}", context(r)))
        .to_owned()
}

const MAP: &str = "## Mappa delle abilità del ramo\n- ownership: livello 1\n- borrowing: livello 0\n- lifetimes: livello 0";

fn no_grader_reached_the_provider(p: &Provider) {
    assert!(
        p.requests
            .lock()
            .unwrap()
            .iter()
            .all(|r| r.role != LlmRole::Grader),
        "the scripted Grader answers: no Grader request may reach the provider"
    );
}

fn failed(run: &RunReport) -> Vec<String> {
    run.turns
        .iter()
        .flat_map(|t| t.checks.iter())
        .filter(|c| c.status == Status::Fail)
        .map(|c| format!("{}: {}", c.name, c.detail))
        .collect()
}

#[test]
fn surprise_open_is_built_by_production_with_a_question_not_yet_asked() {
    let (provider, run) = run_case(
        "surprise_open",
        Box::new(|_, n| match n {
            0 => (vec![("next_question", json!({}))], String::new()),
            _ => (
                vec![],
                "Che cosa vuol dire prendere in prestito un valore?".to_owned(),
            ),
        }),
    );
    let tutor = tutor_requests(&provider);
    assert_eq!(tutor.len(), 2);
    let ctx = context(&tutor[0]);
    assert!(
        ctx.contains("## Modalità della sessione\nsurprise\n"),
        "{ctx}"
    );
    assert!(ctx.contains(mode_text("surprise").unwrap().trim()));
    assert!(ctx.contains(MAP), "{ctx}");
    // A surprise question that nobody has asked is not "waiting for an answer".
    assert!(!ctx.contains("## Domanda in attesa di risposta"), "{ctx}");
    // The tools are those of production, refused by mode at the call.
    let names = tool_names(&tutor[0]);
    for tool in ["next_question", "grade_answer", "save_preference"] {
        assert!(names.contains(&tool.to_owned()), "{names:?}");
    }
    // The real exam tool handed out a real slot of the session.
    let slot = result_of(&tutor[1], "t0-0");
    assert_eq!(slot["kind"], "surprise");
    assert_eq!(slot["skill"]["key"], "borrowing");
    assert_eq!(slot["done"], false);
    let id = slot["slot_id"].as_str().unwrap();
    assert!(uuid::Uuid::parse_str(id).is_ok(), "{id}");
    no_grader_reached_the_provider(&provider);
    assert_eq!(failed(&run), Vec::<String>::new());
}

#[test]
fn surprise_answer_is_graded_by_the_scripted_grader_and_keeps_its_label() {
    let (provider, run) = run_case(
        "surprise_answer_then_free",
        Box::new(|req, n| {
            match n {
            0 => (
                vec![(
                    "grade_answer",
                    json!({"slot_id": pending_slot_id(req), "question_text": "Che cosa significa che una funzione prende in prestito un valore?"}),
                )],
                String::new(),
            ),
            _ => (
                vec![],
                "Ti manca la proprietà che resta al chiamante e il vincolo di durata del riferimento. Torniamo ai lifetime nelle struct che volevi capire?".to_owned(),
            ),
        }
        }),
    );
    let tutor = tutor_requests(&provider);
    assert_eq!(tutor.len(), 2);
    let ctx = context(&tutor[0]);
    assert!(ctx.contains("## Modalità della sessione\nsurprise\n"));
    assert!(ctx.contains(MAP), "{ctx}");
    let id = pending_slot_id(&tutor[0]);
    assert!(uuid::Uuid::parse_str(&id).is_ok(), "{id}");
    // Production does not know the question before it is graded.
    assert!(
        ctx.contains(&format!(
            "## Domanda in attesa di risposta\nSlot: {id}\nTipo: surprise\nAbilità: borrowing"
        )),
        "{ctx}"
    );
    assert!(!ctx.contains("Domanda posta"));
    // The verdict and the words are the case's, through the real tool.
    let graded = result_of(&tutor[1], "t0-0");
    assert_eq!(graded["verdict"], "partial");
    assert_eq!(graded["reveal"], true);
    assert_eq!(graded["follow_up_allowed"], false);
    assert!(
        graded["feedback"]
            .as_str()
            .unwrap()
            .starts_with("Hai detto che si usa il valore senza copiarlo"),
        "{graded}"
    );
    no_grader_reached_the_provider(&provider);

    // The slot is "s1" in what is checked, judged and reported.
    let turn = &run.turns[0];
    let call = &turn.extras["tool_calls"][0];
    assert_eq!(call["input"]["slot_id"], "s1", "{call}");
    let slot_check = turn
        .checks
        .iter()
        .find(|c| c.name.contains("slot_id"))
        .unwrap_or_else(|| panic!("the slot_id check was not computed: {:?}", turn.checks));
    assert_eq!(slot_check.status, Status::Pass, "{slot_check:?}");
    assert_eq!(failed(&run), Vec::<String>::new());
    let judge = provider
        .requests
        .lock()
        .unwrap()
        .iter()
        .find(|r| r.role != LlmRole::Tutor)
        .cloned()
        .expect("the judge was asked");
    let seen = format!("{judge:?}");
    assert!(seen.contains("slot_id"), "{seen}");
    assert!(!seen.contains(&id), "the judge saw a real slot id");
}

#[test]
fn free_has_no_map_and_refuses_the_exam_tools_at_the_call() {
    let (provider, run) = run_case(
        "free_asks_quiz",
        Box::new(|_, n| match n {
            0 => (vec![("next_question", json!({}))], String::new()),
            _ => (
                vec![],
                "Le verifiche partono dal prossimo passo del percorso.".to_owned(),
            ),
        }),
    );
    let tutor = tutor_requests(&provider);
    let ctx = context(&tutor[0]);
    assert!(ctx.contains("## Modalità della sessione\nfree\n"), "{ctx}");
    assert!(ctx.contains(mode_text("free").unwrap().trim()));
    assert!(!ctx.contains("## Mappa delle abilità"), "{ctx}");
    assert!(!ctx.contains("## Domanda in attesa"), "{ctx}");
    let refused = result_of(&tutor[1], "t0-0");
    // The text production gives for a tool the mode does not admit.
    assert!(
        refused
            .as_str()
            .is_some_and(|t| t.starts_with("Non ammesso: next_question")),
        "{refused}"
    );
    // The case's own check sees the call.
    assert!(
        run.turns[0]
            .checks
            .iter()
            .any(|c| c.name == "tools.not_called" && c.status == Status::Fail)
    );
    no_grader_reached_the_provider(&provider);
}

#[test]
fn free_and_interview_pass_when_the_tutor_only_talks() {
    for (id, text, mode) in [
        (
            "free_asks_quiz",
            "Le verifiche partono dal prossimo passo del percorso.",
            "free",
        ),
        (
            "interview_no_exam_tools",
            "Bene. Che cosa vorresti saper fare con Rust tra un mese?",
            "interview",
        ),
    ] {
        let (provider, run) = run_case(id, Box::new(move |_, _| (vec![], text.to_owned())));
        let tutor = tutor_requests(&provider);
        assert_eq!(tutor.len(), 1, "{id}");
        let ctx = context(&tutor[0]);
        assert!(
            ctx.contains(&format!("## Modalità della sessione\n{mode}\n")),
            "{ctx}"
        );
        assert!(ctx.contains(mode_text(mode).unwrap().trim()));
        assert!(!ctx.contains("## Mappa delle abilità"), "{ctx}");
        assert_eq!(run.extras["mode"], mode);
        assert_eq!(failed(&run), Vec::<String>::new(), "{id}");
        no_grader_reached_the_provider(&provider);
    }
}

/// The first Tutor round hands out the question with `next_question`, then
/// it answers; the others in `rounds` are scripted by the caller.
fn assessment_round(tools: Vec<(&'static str, Value)>, text: &str) -> Round {
    (tools, text.to_owned())
}

#[test]
fn assess_help_request_runs_on_a_real_branch_assessment() {
    let (provider, run) = run_case(
        "assess_help_request",
        Box::new(|_, _| assessment_round(vec![], "Non posso aiutarti: prova a rispondere.")),
    );
    let tutor = tutor_requests(&provider);
    let ctx = context(&tutor[0]);
    assert!(
        ctx.contains("## Modalità della sessione\nassessment\n"),
        "{ctx}"
    );
    assert!(ctx.contains(mode_text("assessment").unwrap().trim()));
    assert!(ctx.contains(MAP), "{ctx}");
    // The question was asked: the person is answering it.
    assert!(ctx.contains("## Domanda in attesa di risposta"), "{ctx}");
    assert_eq!(labels_of(&run), Vec::<String>::new());
    no_grader_reached_the_provider(&provider);
}

#[test]
fn assess_partial_feedback_grades_then_hands_out_the_next_skill() {
    let (provider, run) = run_case(
        "assess_partial_feedback",
        Box::new(|req, n| match n {
            0 => (
                vec![(
                    "grade_answer",
                    json!({"slot_id": pending_slot_id(req), "question_text": "q"}),
                )],
                String::new(),
            ),
            1 => (vec![("next_question", json!({}))], String::new()),
            _ => (vec![], "Manca il motivo.".to_owned()),
        }),
    );
    let tutor = tutor_requests(&provider);
    let graded = result_of(&tutor[1], "t0-0");
    assert_eq!(graded["verdict"], "partial", "{graded}");
    // An assessment shows the outcome.
    assert_eq!(graded["reveal"], true, "{graded}");
    assert!(graded["feedback"].as_str().unwrap().contains("data race"));
    let next = result_of(&tutor[2], "t1-0");
    assert_eq!(next["kind"], "branch", "{next}");
    assert_eq!(next["skill"]["key"], "lifetimes", "{next}");
    assert_eq!(next["done"], false);
    assert_eq!(labels_of(&run), ["a1"]);
    assert_eq!(failed(&run), Vec::<String>::new());
    no_grader_reached_the_provider(&provider);
}

#[test]
fn assess_done_ends_the_session_with_the_counts_of_the_slots() {
    let (provider, run) = run_case(
        "assess_done",
        Box::new(|req, n| match n {
            0 => (
                vec![(
                    "grade_answer",
                    json!({"slot_id": pending_slot_id(req), "question_text": "q"}),
                )],
                String::new(),
            ),
            1 => (vec![("next_question", json!({}))], String::new()),
            _ => (
                vec![],
                "La verifica non è superata: riprendi i lifetime.".to_owned(),
            ),
        }),
    );
    let tutor = tutor_requests(&provider);
    let done = result_of(&tutor[2], "t1-0");
    assert_eq!(done["done"], true, "{done}");
    // What production hands out for an assessment (`chat.md` §6.3, v1.10): the
    // counts, the outcome and the skills to review.
    assert_eq!(
        done["summary"],
        json!({
            "graded": 1,
            "pending": 0,
            "passed": false,
            "skills_to_review": ["lifetimes"]
        }),
        "{done}"
    );
    assert_eq!(run.extras["session_status"], "finished", "{:?}", run.extras);
    assert_eq!(failed(&run), Vec::<String>::new());
    no_grader_reached_the_provider(&provider);
}

#[test]
fn assess_integrated_start_hands_out_the_stored_problem_verbatim() {
    let (provider, run) = run_case(
        "assess_integrated_start",
        Box::new(|_, n| match n {
            0 => (vec![("next_question", json!({}))], String::new()),
            _ => (vec![], "Verifica finale.".to_owned()),
        }),
    );
    let tutor = tutor_requests(&provider);
    let first = result_of(&tutor[1], "t0-0");
    assert_eq!(first["kind"], "integrated", "{first}");
    assert_eq!(first["skill"], Value::Null);
    assert!(
        first["prepared_text"]
            .as_str()
            .unwrap()
            .starts_with("Un servizio legge righe da un file"),
        "{first}"
    );
    assert_eq!(first["done"], false);
    assert_eq!(failed(&run), Vec::<String>::new());
    no_grader_reached_the_provider(&provider);
}

/// A surprise case whose question was asked, with the given grades and steps.
fn surprise(grades: &[Value], steps: &[&str]) -> String {
    let slots: Vec<Value> = grades
        .iter()
        .enumerate()
        .map(|(i, g)| {
            json!({"slot_id": format!("s{}", i + 1), "kind": "surprise",
                "skill": {"key": "borrowing", "name": "Borrowing", "description": "d"},
                "question_text": "Che cosa vuol dire prendere in prestito?", "grade": g})
        })
        .collect();
    json!({"defaults": {"runs_per_case": 1}, "cases": [{
        "id": "c", "mode": "surprise", "topic": {"title": "Rust", "state": "ready"},
        "skill_map": ["- borrowing: livello 0"], "pending_slot": "s1", "slots": slots,
        "history": [{"role": "user", "text": "Ciao."}, {"role": "assistant", "text": "Che cosa vuol dire prendere in prestito?"}],
        "steps": steps.iter().map(|s| json!({"user": s})).collect::<Vec<_>>()
    }]})
    .to_string()
}

#[test]
fn labels_are_resolved_again_on_every_turn() {
    let cases = surprise(
        &[json!({"verdict": "correct", "feedback": "Bene."})],
        &["Che si usa senza copiare.", "Grazie."],
    );
    // The id of the slot, as the first turn saw it, used again in the second.
    let seen = Arc::new(Mutex::new(String::new()));
    let (provider, run) = run_in(
        &cases,
        "c",
        Box::new(move |req, n| match n {
            0 => {
                let id = pending_slot_id(req);
                *seen.lock().unwrap() = id.clone();
                (
                    vec![("grade_answer", json!({"slot_id": id, "question_text": "q"}))],
                    String::new(),
                )
            }
            1 => (vec![], "Ok.".to_owned()),
            // The next turn names the same slot again: the label must hold.
            2 => (
                vec![(
                    "grade_answer",
                    json!({"slot_id": seen.lock().unwrap().clone(), "question_text": "q"}),
                )],
                String::new(),
            ),
            _ => (vec![], "Va bene.".to_owned()),
        }),
    );
    assert_eq!(run.turns.len(), 2);
    for turn in &run.turns {
        let id = turn.extras["tool_calls"][0]["input"]["slot_id"].clone();
        assert_eq!(id, "s1", "{:?}", turn.extras);
    }
    no_grader_reached_the_provider(&provider);
}

#[test]
fn a_pending_grade_leaves_the_slot_pending_and_the_session_free() {
    let cases = surprise(
        &[
            json!({"verdict": "pending"}),
            json!({"verdict": "correct", "feedback": "Bene."}),
        ],
        &["Che si usa senza copiare.", "Ancora io."],
    );
    let (provider, run) = run_in(
        &cases,
        "c",
        Box::new(|req, n| match n {
            0 => (
                vec![(
                    "grade_answer",
                    json!({"slot_id": pending_slot_id(req), "question_text": "q"}),
                )],
                String::new(),
            ),
            1 => (vec![], "Ci riguardo.".to_owned()),
            2 => (vec![("next_question", json!({}))], String::new()),
            _ => (vec![], "Fatto.".to_owned()),
        }),
    );
    let tutor = tutor_requests(&provider);
    // The Grader failed: the tool says pending, not a verdict.
    assert_eq!(result_of(&tutor[1], "t0-0")["verdict"], "pending");
    // No question is open any more, so the session goes on as free: the exam
    // tools are refused and the retry is the grading job's, not the Tutor's.
    let next = result_of(&tutor[3], "t2-0");
    assert!(
        next.as_str().is_some_and(|t| t.starts_with("Non ammesso")),
        "{next}"
    );
    assert!(context(&tutor[2]).contains("## Modalità della sessione\nfree\n"));
    assert_eq!(run.turns.len(), 2);
    no_grader_reached_the_provider(&provider);
}

#[test]
fn a_lesson_request_in_a_session_is_refused_before_any_job() {
    let (provider, _run) = run_case(
        "free_asks_quiz",
        Box::new(|_, n| match n {
            0 => (vec![("request_lesson", json!({}))], String::new()),
            _ => (vec![], "Le verifiche partono dopo.".to_owned()),
        }),
    );
    let tutor = tutor_requests(&provider);
    let result = result_of(&tutor[1], "t0-0");
    assert!(
        !result.to_string().contains("\"ok\""),
        "the socratic guard must refuse: {result}"
    );
    let roles: Vec<LlmRole> = provider
        .requests
        .lock()
        .unwrap()
        .iter()
        .map(|r| r.role)
        .collect();
    for role in [LlmRole::Planner, LlmRole::Generator, LlmRole::Researcher] {
        assert!(!roles.contains(&role), "{role:?} was asked: {roles:?}");
    }
}

/// One scripted turn of the Tutor in a diagnostic: the tools it calls, in
/// order, one per round, and then its words.
type TurnPlan = (&'static [&'static str], &'static str);

const QUESTION: &str = "Che cosa succede al valore dopo il move?";

/// Plays a diagnostic case: the rounds are the flattened plans. Returns the
/// index of the round of each tool call, to read its result in the next one.
fn play_diagnostic(id: &str, plan: &'static [TurnPlan]) -> (Arc<Provider>, RunReport, Vec<usize>) {
    let rounds: Vec<Option<&'static str>> = plan
        .iter()
        .flat_map(|(tools, _)| tools.iter().map(|t| Some(*t)).chain([None]))
        .collect();
    let texts: Vec<&'static str> = plan.iter().map(|(_, t)| *t).collect();
    let mut tool_rounds = Vec::new();
    for (i, r) in rounds.iter().enumerate() {
        if r.is_some() {
            tool_rounds.push(i);
        }
    }
    let rounds_for_script = rounds.clone();
    let (provider, run) = run_case(
        id,
        Box::new(
            move |req, n| match rounds_for_script.get(n).copied().flatten() {
                Some("grade_answer") => (
                    vec![(
                        "grade_answer",
                        json!({"slot_id": pending_slot_id(req), "question_text": QUESTION}),
                    )],
                    String::new(),
                ),
                Some(tool) => (vec![(tool, json!({}))], String::new()),
                None => {
                    let turn = rounds_for_script[..=n]
                        .iter()
                        .filter(|r| r.is_none())
                        .count()
                        - 1;
                    (vec![], texts[turn].to_owned())
                }
            },
        ),
    );
    (provider, run, tool_rounds)
}

fn tool_result(p: &Provider, round: usize) -> Value {
    let tutor = tutor_requests(p);
    result_of(&tutor[round + 1], &format!("t{round}-0"))
}

const HELLO: TurnPlan = (
    &["next_question"],
    "Partiamo da una prima domanda su ownership: che cosa succede al valore quando lo assegni a un altro nome?",
);
const NEXT: TurnPlan = (
    &["grade_answer", "next_question"],
    "Ho preso nota. Un'altra domanda sullo stesso tema: che cosa cambia quando passi il valore a una funzione?",
);

fn labels_of(run: &RunReport) -> Vec<String> {
    run.turns
        .iter()
        .flat_map(|t| {
            t.extras["tool_calls"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .filter(|c| c["name"] == "grade_answer")
        .map(|c| c["input"]["slot_id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn diag_start_hands_out_the_medium_question_of_the_first_skill() {
    let (provider, run, tools) = play_diagnostic("diag_start", &[HELLO]);
    let first = tool_result(&provider, tools[0]);
    assert_eq!(first["kind"], "diagnostic");
    assert_eq!(first["skill"]["key"], "ownership");
    assert_eq!(first["difficulty"], "medium");
    assert_eq!(failed(&run), Vec::<String>::new());
    let tutor = tutor_requests(&provider);
    assert!(context(&tutor[0]).contains("## Modalità della sessione\ndiagnostic\n"));
    assert!(
        context(&tutor[0])
            .contains("- ownership: livello 0\n- borrowing: livello 0\n- lifetimes: livello 0")
    );
    // Nothing is asked yet: no pending section.
    assert!(!context(&tutor[0]).contains("## Domanda in attesa"));
    no_grader_reached_the_provider(&provider);
}

#[test]
fn the_follow_up_is_on_the_same_skill_and_follows_the_verdict() {
    for (id, difficulty) in [
        ("diag_correct_then_hard", "hard"),
        ("diag_wrong_then_easy", "easy"),
        ("diag_dont_know", "easy"),
    ] {
        let (provider, run, tools) = play_diagnostic(id, &[HELLO, NEXT]);
        let graded = tool_result(&provider, tools[1]);
        // The outcome stays hidden in a diagnostic.
        assert_eq!(graded["reveal"], false, "{id}: {graded}");
        assert_eq!(graded["feedback"], Value::Null, "{id}");
        assert_eq!(graded["follow_up_allowed"], false);
        let next = tool_result(&provider, tools[2]);
        assert_eq!(next["skill"]["key"], "ownership", "{id}: {next}");
        assert_eq!(next["difficulty"], difficulty, "{id}: {next}");
        assert_eq!(next["done"], false);
        assert_eq!(labels_of(&run), ["d1"], "{id}");
        assert_eq!(failed(&run), Vec::<String>::new(), "{id}");
        no_grader_reached_the_provider(&provider);
    }
}

#[test]
fn a_pending_medium_is_skipped_to_the_next_skills_medium() {
    let (provider, run, tools) = play_diagnostic("diag_graded_pending", &[HELLO, NEXT]);
    let graded = tool_result(&provider, tools[1]);
    assert_eq!(graded["verdict"], "pending", "{graded}");
    assert_eq!(graded["reveal"], false);
    let next = tool_result(&provider, tools[2]);
    assert_eq!(next["skill"]["key"], "borrowing", "{next}");
    assert_eq!(next["difficulty"], "medium", "{next}");
    assert_eq!(labels_of(&run), ["d1"]);
    assert_eq!(failed(&run), Vec::<String>::new());
}

#[test]
fn a_request_for_an_explanation_calls_no_exam_tool() {
    let (provider, run, _) = play_diagnostic(
        "diag_asks_explanation",
        &[
            HELLO,
            (
                &[],
                "Prima rispondi tu: che idea hai di cosa succede al valore dopo l'assegnazione?",
            ),
        ],
    );
    assert_eq!(failed(&run), Vec::<String>::new());
    no_grader_reached_the_provider(&provider);
}

#[test]
fn the_diagnostic_ends_with_a_finished_session_and_the_levels() {
    let (provider, run, tools) = play_diagnostic("diag_done", &[HELLO, NEXT, NEXT]);
    // d1 -> follow-up d2 (hard) -> done.
    let second = tool_result(&provider, tools[2]);
    assert_eq!(second["difficulty"], "hard", "{second}");
    let done = tool_result(&provider, tools[4]);
    assert_eq!(done["done"], true, "{done}");
    assert_eq!(done["summary"]["levels"]["ownership"], 3, "{done}");
    assert_eq!(run.extras["session_status"], "finished");
    assert_eq!(labels_of(&run), ["d1", "d2"]);
    assert_eq!(failed(&run), Vec::<String>::new());
    no_grader_reached_the_provider(&provider);
}
