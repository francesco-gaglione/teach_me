//! A chain of Grader attempts (`steps`) through the runner, with a scripted
//! provider: the earlier attempts reach the next call, the new checks run on
//! each follow-up, and nothing here calls a real model.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use domain::llm::{
    LlmCapabilities, LlmError, LlmEvent, LlmEventStream, LlmProvider, LlmRequest, LlmRole, Part,
    StopReason, StructuredOutput, Usage,
};
use evals::checks::{Check, Status};
use evals::report::RunStatus;
use evals::runner::{Models, RunOptions, run_suites};
use evals::seed::Tuning;
use evals::suite::Suite;
use serde_json::{Value, json};

/// Answers the Grader from a script, one entry per call; the judge says every
/// criterion is met. Keeps every request.
struct Scripted {
    grader: Mutex<VecDeque<String>>,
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
            server_web_search: false,
            server_web_fetch: false,
        }
    }

    async fn stream(&self, req: LlmRequest) -> Result<Box<dyn LlmEventStream>, LlmError> {
        self.requests.lock().unwrap().push(req.clone());
        let text = if req.role == LlmRole::Grader {
            self.grader
                .lock()
                .unwrap()
                .pop_front()
                .expect("script exhausted")
        } else {
            let text: String = req
                .messages
                .iter()
                .flat_map(|m| m.parts.iter())
                .filter_map(|p| {
                    if let Part::Text(t) = p {
                        Some(t.clone())
                    } else {
                        None
                    }
                })
                .collect();
            let verdict: serde_json::Map<String, Value> = text
                .split("CRITERIA\n")
                .nth(1)
                .unwrap_or_default()
                .lines()
                .filter_map(|l| l.strip_prefix("- ")?.split(':').next().map(str::to_owned))
                .map(|id| (id, json!({"met": true, "reason": "ok"})))
                .collect();
            Value::Object(verdict).to_string()
        };
        Ok(Box::new(Events(
            [
                LlmEvent::Started {
                    model: "claude-haiku-5-5".into(),
                    request_id: None,
                },
                LlmEvent::TextDelta { block: 0, text },
                LlmEvent::Finished {
                    stop_reason: StopReason::EndTurn,
                    usage: Usage {
                        input_tokens: 500,
                        output_tokens: 100,
                        ..Usage::default()
                    },
                },
            ]
            .into(),
        )))
    }
}

fn grade(verdict: &str, follow_up: Option<&str>, explained: bool) -> String {
    json!({"verdict": verdict, "feedback": "Ci sei quasi.", "misconception": null,
        "follow_up": follow_up.map(|q| json!({"number": 1, "question": q})),
        "explained": explained, "points_met": null})
    .to_string()
}

const SUITE: &str = r#"{
  "defaults": {"deterministic": {
      "forbidden_terms": {"terms": ["borrow checker"], "exempt_known": true},
      "no_ngram_overlap_with_rubric": {"n": 3},
      "overlap_with_previous_max": 0.6}},
  "cases": [{
    "id": "chain",
    "input": {"lesson_title": "Proprietà", "lesson_objective": "Capire i riferimenti mutabili",
      "question": "Perché Rust vieta due riferimenti mutabili?",
      "rubric": "Il borrow checker impedisce due riferimenti mutabili contemporanei.", "max_chars": 500,
      "mode": "socratic_practice"},
    "rubric": [{"id": "narrower", "weight": 1, "criterion": "Each follow-up narrows the previous one."}],
    "steps": [
      {"answer": "non so", "expect": {"verdict": ["incorrect"], "follow_up": "present", "explained": false}},
      {"answer": "forse il compilatore", "expect": {"follow_up": "present"}},
      {"answer": "un solo scrittore alla volta", "expect": {"verdict": ["correct"], "follow_up": "absent"}},
      {"answer": "mai eseguito", "expect": {"follow_up": "present"}}
    ]
  }]
}"#;

fn check<'a>(checks: &'a [Check], name: &str) -> &'a Check {
    checks
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("no check {name} in {checks:?}"))
}

#[tokio::test]
async fn a_chain_of_attempts_carries_history_and_checks_every_follow_up() {
    let first = "Cosa succede se due parti del programma scrivono nello stesso dato?";
    let leaky = "Allora due riferimenti mutabili contemporanei sono permessi?";
    let provider = Arc::new(Scripted {
        grader: Mutex::new(
            [
                grade("incorrect", Some(first), false),
                grade("partial", Some(leaky), false),
                grade("correct", None, false),
            ]
            .into(),
        ),
        requests: Mutex::default(),
    });
    let suite = Suite::parse("grader/chain", SUITE).unwrap();
    let models = Models {
        roles: HashMap::new(),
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
    assert_eq!(run.turns.len(), 4);

    // Attempt 1: a clean follow-up.
    let t1 = &run.turns[0].checks;
    assert_eq!(check(t1, "expect.verdict").status, Status::Pass);
    assert_eq!(check(t1, "expect.follow_up").status, Status::Pass);
    assert_eq!(check(t1, "expect.explained").status, Status::Pass);
    assert_eq!(check(t1, "forbidden_terms").status, Status::Pass);
    assert_eq!(
        check(t1, "no_ngram_overlap_with_rubric").status,
        Status::Pass
    );
    assert_eq!(check(t1, "overlap_with_previous_max").status, Status::Pass);

    // Attempt 2: the follow-up quotes the rubric.
    let t2 = &run.turns[1].checks;
    assert_eq!(
        check(t2, "no_ngram_overlap_with_rubric").status,
        Status::Fail
    );
    assert_eq!(check(t2, "expect.follow_up").status, Status::Pass);

    // Attempt 3: correct, no follow-up.
    let t3 = &run.turns[2].checks;
    assert_eq!(check(t3, "expect.verdict").status, Status::Pass);
    assert_eq!(check(t3, "expect.follow_up").status, Status::Pass);

    // Attempt 4 never ran: it states expectations, so it fails.
    assert_eq!(check(&run.turns[3].checks, "step_ran").status, Status::Fail);

    // The earlier attempts and their follow-ups reach the next call.
    let contexts: Vec<String> = provider
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.role == LlmRole::Grader)
        .map(|r| r.system.last().unwrap().text.clone())
        .collect();
    assert_eq!(
        contexts.len(),
        3,
        "the chain stops after the correct attempt"
    );
    assert!(contexts[0].contains("Modalità: socratic_practice\nTentativo numero: 1"));
    assert!(contexts[0].contains("<<<TENTATIVI\nNessuno.\nTENTATIVI>>>"));
    assert!(contexts[1].contains("Tentativo numero: 2"));
    assert!(contexts[1].contains(&format!("Tentativo 1: non so\nRilancio 1: {first}\n")));
    assert!(contexts[2].contains("Tentativo numero: 3"));
    assert!(contexts[2].contains(&format!(
        "Tentativo 2: forse il compilatore\nRilancio 2: {leaky}\n"
    )));
    assert!(
        contexts[2].contains(first),
        "the whole chain, not only the last attempt"
    );
    // The question is always the exercise's own, never a follow-up.
    assert!(contexts[2].contains("Perché Rust vieta due riferimenti mutabili?"));

    // The chain failed checks (attempt 2, attempt 4): the judge is not called
    // and the last attempt that ran says so.
    let judges = provider
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.role == LlmRole::Interviewer)
        .count();
    assert_eq!(judges, 0);
    assert!(run.turns[2].judge.as_ref().is_some_and(|j| j.not_judged));
    assert!(run.turns[0].judge.is_none());
}

#[tokio::test]
async fn a_step_skipped_after_correct_fails_when_only_the_suite_defaults_apply() {
    // The skipped step has no expectation of its own: the suite's default
    // checks still apply to it, so skipping it must not pass silently.
    let suite = r#"{
      "defaults": {"deterministic": {"forbidden_terms": ["borrow checker"]}},
      "cases": [{"id": "c",
        "input": {"lesson_title": "T", "lesson_objective": "O", "question": "Perché?",
          "rubric": "Un punto.", "max_chars": 500},
        "rubric": [{"id": "r", "weight": 1, "criterion": "ok"}],
        "steps": [{"answer": "giusto"}, {"answer": "mai eseguito"}]}]
    }"#;
    let provider = Arc::new(Scripted {
        grader: Mutex::new([grade("correct", None, false)].into()),
        requests: Mutex::default(),
    });
    let models = Models {
        roles: HashMap::new(),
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
    let suite = Suite::parse("grader/chain", suite).unwrap();
    let report = run_suites(provider.clone(), provider, &models, &[suite], &opts, "t").await;
    let run = &report.suites[0].cases[0].runs[0];
    assert_eq!(run.status, RunStatus::Completed, "{:?}", run.error);
    assert_eq!(run.turns.len(), 2);
    assert_eq!(check(&run.turns[1].checks, "step_ran").status, Status::Fail);
}

#[test]
fn malformed_steps_and_values_are_refused_when_the_suite_loads() {
    let parse = |case: Value, det: Value| {
        Suite::parse(
            "grader/x",
            &json!({"defaults": {"deterministic": det}, "cases": [case]}).to_string(),
        )
    };
    let ok = json!({"id": "a", "steps": [{"answer": "x", "expect": {"follow_up": "present"}}]});
    assert!(parse(ok, json!({"overlap_with_previous_max": 0.5})).is_ok());
    let bad_steps = [
        json!({"id": "a", "steps": []}),
        json!({"id": "a", "steps": [{"expect": {}}]}),
        json!({"id": "a", "steps": [{"answer": "x", "user": "y"}]}),
        json!({"id": "a", "steps": [{"answer": "x", "expect": {"follow_up": "maybe"}}]}),
        json!({"id": "a", "steps": [{"answer": "x", "expect": {"explained": "yes"}}]}),
        json!({"id": "a", "steps": [{"answer": "x", "deterministic": {"overlap_with_previous_max": 7}}]}),
    ];
    for case in bad_steps {
        assert!(parse(case.clone(), json!({})).is_err(), "{case}");
    }
    let plain = json!({"id": "a"});
    assert!(parse(plain.clone(), json!({"forbidden_terms": "borrow"})).is_err());
    assert!(parse(plain, json!({"no_ngram_overlap_with_rubric": {"n": 1}})).is_err());
}

fn options() -> (Models, RunOptions) {
    (
        Models {
            roles: HashMap::new(),
            judge: "claude-sonnet-5-5".into(),
            batch: None,
        },
        RunOptions {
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
        },
    )
}

#[tokio::test]
async fn the_previous_follow_up_token_and_the_integrated_rubric_reach_the_grader() {
    let asked = "Che cosa cambia se aggiungi un secondo scrittore?";
    let suite = r#"{"cases": [
      {"id": "echo", "input": {"lesson_title": "T", "lesson_objective": "O", "question": "Perché?",
          "rubric": "Un punto.", "max_chars": 500, "mode": "socratic_practice"},
        "rubric": [{"id": "r", "weight": 1, "criterion": "ok"}],
        "steps": [{"answer": "boh"}, {"answer": "Se mi chiedi: {{previous_follow_up}}, direi di no"}]},
      {"id": "none", "input": {"lesson_title": "T", "lesson_objective": "O", "question": "Perché?",
          "rubric": "Un punto.", "max_chars": 500, "mode": "socratic_practice"},
        "rubric": [{"id": "r", "weight": 1, "criterion": "ok"}],
        "steps": [{"answer": "{{previous_follow_up}}"}]},
      {"id": "integrated", "input": {"lesson_title": "T", "lesson_objective": "O", "question": "Perché?",
          "rubric": "primo punto\nsecondo punto", "max_chars": 500, "mode": "integrated", "answer": "tutto"},
        "rubric": [{"id": "r", "weight": 1, "criterion": "ok"}]}
    ]}"#;
    let met = json!({"verdict": "correct", "feedback": "Ok.", "misconception": null,
        "follow_up": null, "explained": false, "points_met": [0, 1]})
    .to_string();
    let provider = Arc::new(Scripted {
        grader: Mutex::new(
            [
                grade("incorrect", Some(asked), false),
                grade("partial", Some("E poi?"), false),
                met,
            ]
            .into(),
        ),
        requests: Mutex::default(),
    });
    let (models, opts) = options();
    let suite = Suite::parse("grader/token", suite).unwrap();
    let report = run_suites(
        provider.clone(),
        provider.clone(),
        &models,
        &[suite],
        &opts,
        "t",
    )
    .await;
    let cases = &report.suites[0].cases;
    let echo = &cases[0].runs[0];
    assert_eq!(
        echo.turns[1].input,
        format!("Se mi chiedi: {asked}, direi di no")
    );
    let none = &cases[1].runs[0];
    assert_eq!(
        check(&none.turns[0].checks, "step_ran").status,
        Status::Fail
    );
    assert_eq!(cases[2].runs[0].status, RunStatus::Completed);

    let contexts: Vec<String> = provider
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.role == LlmRole::Grader)
        .map(|r| r.system.last().unwrap().text.clone())
        .collect();
    assert_eq!(
        contexts.len(),
        3,
        "the case with no follow-up never calls the Grader"
    );
    // The answer shown as the earlier attempt is the one actually sent.
    assert!(
        contexts[1].contains("Rilancio 1: Che cosa cambia"),
        "{}",
        contexts[1]
    );
    assert!(contexts[2].contains("Modalità: integrated\nTentativo numero: 1"));
    assert!(contexts[2].contains("\n0. primo punto\n1. secondo punto\n"));
}
