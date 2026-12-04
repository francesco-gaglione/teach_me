#![allow(clippy::too_many_lines, clippy::doc_markdown)] // a developer tool, not the server
//! The Tutor modes suite end to end with a scripted provider: the
//! context carries the mode, the skill map and the pending slot, and the
//! scripted slots answer the tool calls. Nothing here calls a real model.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use domain::llm::{
    LlmCapabilities, LlmError, LlmEvent, LlmEventStream, LlmProvider, LlmRequest, LlmRole, Part,
    StopReason, StructuredOutput, Usage,
};
use evals::checks::Status;
use evals::report::RunStatus;
use evals::runner::{Models, RunOptions, run_suites};
use evals::seed::Tuning;
use evals::suite::Suite;
use serde_json::{Value, json};

/// One scripted round of the Tutor: tool calls (name, input) and/or text.
type Round = (Vec<(&'static str, Value)>, &'static str);

struct Scripted {
    rounds: Mutex<VecDeque<Round>>,
    requests: Mutex<Vec<LlmRequest>>,
}

struct Events(VecDeque<LlmEvent>);

#[async_trait]
impl LlmEventStream for Events {
    async fn next(&mut self) -> Option<Result<LlmEvent, LlmError>> {
        self.0.pop_front().map(Ok)
    }
}

#[async_trait]
impl LlmProvider for Scripted {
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
        self.requests.lock().unwrap().push(req);
        let (calls, text) = if tutor {
            self.rounds.lock().unwrap().pop_front().unwrap_or_default()
        } else {
            (vec![], "{}")
        };
        let mut events = VecDeque::from([LlmEvent::Started {
            model: "claude-sonnet-5-5".into(),
            request_id: None,
        }]);
        if !text.is_empty() {
            events.push_back(LlmEvent::TextDelta {
                block: 0,
                text: text.to_owned(),
            });
        }
        let stop = if calls.is_empty() {
            StopReason::EndTurn
        } else {
            StopReason::ToolUse
        };
        for (i, (name, input)) in calls.into_iter().enumerate() {
            events.push_back(LlmEvent::ToolCallFinished {
                block: 1 + u32::try_from(i).unwrap(),
                id: format!("t{i}"),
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

const SUITE: &str = r#"{
  "defaults": {"runs_per_case": 1},
  "cases": [{
    "id": "diagnostic_next",
    "mode": "diagnostic",
    "topic": {"title": "Rust", "state": "ready"},
    "skill_map": ["- ownership: livello 1", "- borrowing: livello 0"],
    "summary": {"levels": {"ownership": 1}},
    "pending_slot": "s1",
    "slots": [
      {"slot_id": "s1", "kind": "diagnostic", "difficulty": "medium", "skill": {"key": "ownership", "name": "Ownership", "description": "d"},
       "question_text": "Che cosa succede al valore dopo il move?", "grade": {"verdict": "partial", "feedback": "Manca il perché."}},
      {"slot_id": "s2", "kind": "diagnostic", "difficulty": "hard", "skill": {"key": "borrowing", "name": "Borrowing", "description": "d"},
       "grade": {"verdict": "correct"}}
    ],
    "history": [
      {"role": "user", "text": "Cominciamo."},
      {"role": "assistant", "text": "Che cosa succede al valore dopo il move?"}
    ],
    "steps": [{"user": "Non si può più usare.",
      "expect": {"tools": {"called": ["grade_answer", "next_question"], "tool_order": ["grade_answer", "next_question"], "max_calls": 2}}}]
  }]
}"#;

fn text_of(req: &LlmRequest, tool_result_of: &str) -> Option<Value> {
    req.messages
        .iter()
        .flat_map(|m| m.parts.iter())
        .rev()
        .find_map(|p| match p {
            Part::ToolResult {
                tool_use_id,
                content,
                ..
            } if tool_use_id == tool_result_of => serde_json::from_str(content).ok(),
            _ => None,
        })
}

#[tokio::test]
async fn a_modes_case_gets_the_mode_context_and_scripted_slots() {
    let suite = Suite::parse("tutor/modes", SUITE).unwrap();
    let provider = Arc::new(Scripted {
        rounds: Mutex::new(VecDeque::from([
            (
                vec![(
                    "grade_answer",
                    json!({"slot_id": "s1", "question_text": "Che cosa succede al valore dopo il move?"}),
                )],
                "",
            ),
            (vec![("next_question", json!({}))], ""),
            (vec![], "Ecco la prossima domanda."),
        ])),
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
        cases: vec![],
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
    let run = &report.suites[0].cases[0].runs[0];
    assert_eq!(run.status, RunStatus::Completed, "{:?}", run.error);
    assert_eq!(run.turns[0].output, "Ecco la prossima domanda.");

    let requests = provider.requests.lock().unwrap();
    let tutor: Vec<_> = requests
        .iter()
        .filter(|r| r.role == LlmRole::Tutor)
        .collect();
    assert_eq!(tutor.len(), 3);

    // Context: the mode text, the compact map and the pending slot.
    let context = &tutor[0].system.last().unwrap().text;
    assert!(
        context.contains("## Modalità della sessione\ndiagnostic\n"),
        "{context}"
    );
    assert!(context.contains(
        "## Mappa delle abilità del ramo\n- ownership: livello 1\n- borrowing: livello 0"
    ));
    assert!(context.contains(
        "## Domanda in attesa di risposta\nSlot: s1\nTipo: diagnostic\nAbilità: ownership\nDomanda posta: Che cosa succede al valore dopo il move?"
    ));
    // The system block and the shared prefix are the ones of the other modes.
    assert_eq!(tutor[0].system[0].text, tutor[2].system[0].text);

    // Scripted results: no outcome in diagnostic, then the next slot.
    let graded = text_of(tutor[1], "t0").unwrap();
    assert_eq!(graded["verdict"], "partial");
    assert_eq!(graded["reveal"], false);
    assert_eq!(graded["feedback"], Value::Null);
    let next = text_of(tutor[2], "t0").unwrap();
    assert_eq!(next["slot_id"], "s2");
    assert_eq!(next["difficulty"], "hard");
    assert_eq!(next["remaining"], 0);

    // The order check ran and passed; tools.json has the v5 tools (issue #16),
    // so the first turn has no failing `tool_definitions` check.
    let checks = &run.turns[0].checks;
    let order = checks
        .iter()
        .find(|c| c.name == evals::tutor_checks::TOOL_ORDER)
        .unwrap();
    assert_eq!(order.status, Status::Pass, "{order:?}");
    assert!(
        !checks
            .iter()
            .any(|c| c.name == "tool_definitions" && c.status == Status::Fail)
    );
}

fn models() -> Models {
    Models {
        roles: HashMap::from([(LlmRole::Tutor, "claude-sonnet-5-5".to_owned())]),
        judge: "claude-sonnet-5-5".into(),
        batch: None,
    }
}

fn options(max_cost_usd: Option<f64>) -> RunOptions {
    RunOptions {
        runs: Some(1),
        max_cost_usd,
        cases: vec![],
        tuning: Tuning {
            max_searches: 2,
            history_token_budget: 8000,
            max_fetches: 0,
            web_fetch_capable: false,
            wait_factor: 1,
        },
    }
}

const TWO_STEPS: &str = r#"{
  "defaults": {"runs_per_case": 1},
  "cases": [{
    "id": "two_steps", "mode": "assessment", "topic": {"title": "Rust", "state": "ready"},
    "pending_slot": "s1",
    "slots": [
      {"slot_id": "s1", "kind": "branch", "skill": {"key": "ownership", "name": "O", "description": "d"},
       "question_text": "Che cosa fa il move?", "grade": {"verdict": "correct", "feedback": "Bene."}},
      {"slot_id": "s2", "kind": "branch", "skill": {"key": "borrowing", "name": "B", "description": "d"},
       "grade": {"verdict": "incorrect"}}
    ],
    "steps": [{"user": "Sposta la proprietà."}, {"user": "Non lo so."}]
  }]
}"#;

#[tokio::test]
async fn the_pending_slot_section_follows_the_store_between_steps() {
    let suite = Suite::parse("tutor/modes", TWO_STEPS).unwrap();
    let provider = Arc::new(Scripted {
        rounds: Mutex::new(VecDeque::from([
            (
                vec![(
                    "grade_answer",
                    json!({"slot_id": "s1", "question_text": "Che cosa fa il move?"}),
                )],
                "",
            ),
            (vec![("next_question", json!({}))], ""),
            (vec![], "Seconda domanda."),
            (vec![], "Va bene."),
        ])),
        requests: Mutex::default(),
    });
    run_suites(
        provider.clone(),
        provider.clone(),
        &models(),
        &[suite],
        &options(None),
        "t",
    )
    .await;
    let requests = provider.requests.lock().unwrap();
    let ctx: Vec<&String> = requests
        .iter()
        .filter(|r| r.role == LlmRole::Tutor)
        .map(|r| &r.system.last().unwrap().text)
        .collect();
    assert_eq!(ctx.len(), 4);
    // Step 0 starts with s1 pending; after grading and next_question, step 1 shows s2 (no scripted text).
    assert!(ctx[0].contains("Slot: s1") && ctx[0].contains("Domanda posta: Che cosa fa il move?"));
    assert!(ctx[2].contains("Slot: s1"), "not refreshed inside the turn");
    assert!(
        ctx[3].contains("Slot: s2") && !ctx[3].contains("Slot: s1"),
        "{}",
        ctx[3]
    );
    assert!(!ctx[3].contains("Domanda posta"));
}

#[tokio::test]
async fn a_truncated_reply_and_a_tool_loop_fail_a_check_instead_of_aborting() {
    let suite = Suite::parse("tutor/modes", TWO_STEPS).unwrap();
    let looping = (0..10)
        .map(|_| (vec![("next_question", json!({}))], ""))
        .collect();
    let provider = Arc::new(Scripted {
        rounds: Mutex::new(looping),
        requests: Mutex::default(),
    });
    let report = run_suites(
        provider.clone(),
        provider,
        &models(),
        &[suite],
        &options(None),
        "t",
    )
    .await;
    let run = &report.suites[0].cases[0].runs[0];
    assert_eq!(run.status, RunStatus::Completed, "{:?}", run.error);
    assert!(
        run.turns[0]
            .checks
            .iter()
            .any(|c| c.name == "tool_loop" && c.status == Status::Fail)
    );
}

#[tokio::test]
async fn a_tiny_budget_stops_a_modes_case() {
    let suite = Suite::parse("tutor/modes", TWO_STEPS).unwrap();
    let provider = Arc::new(Scripted {
        rounds: Mutex::new(VecDeque::new()),
        requests: Mutex::default(),
    });
    let report = run_suites(
        provider.clone(),
        provider,
        &models(),
        &[suite],
        &options(Some(0.0001)),
        "t",
    )
    .await;
    assert!(report.budget_exhausted);
    let s = &report.suites[0];
    assert!(
        s.cases
            .iter()
            .all(|c| c.runs.iter().all(|r| r.status == RunStatus::BudgetStopped)),
        "{:?}",
        s.cases
            .iter()
            .map(|c| c.runs.iter().map(|r| r.status).collect::<Vec<_>>())
            .collect::<Vec<_>>()
    );
}
