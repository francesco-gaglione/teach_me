#![allow(clippy::too_many_lines, clippy::doc_markdown)] // a developer tool, not the server
//! Golden test: the Tutor request (system blocks, tools, messages) the runner
//! sends for the existing Tutor suites must not change when the Tutor modes
//! are added. The goldens were captured from the code before
//! that change, with one case of each suite (`tests/fixtures/tutor_golden`).
//!
//! The goldens include the embedded Tutor prompts. If the prompts change on
//! purpose (e.g. issue #16), regenerate with `UPDATE_GOLDEN=1 cargo test -p
//! evals --test tutor_context_golden` and review the diff: a diff without a
//! prompt change is a regression of the context builder.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use domain::llm::{
    LlmCapabilities, LlmError, LlmEvent, LlmEventStream, LlmProvider, LlmRequest, LlmRole,
    StopReason, StructuredOutput, Usage,
};
use evals::runner::{Models, RunOptions, run_suites};
use evals::seed::Tuning;
use evals::suite::Suite;

struct Recorder {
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
impl LlmProvider for Recorder {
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
        self.requests.lock().unwrap().push(req.clone());
        let text = if req.role == LlmRole::Interviewer {
            // The judge: no criteria are asked for in a way that matters here.
            "{}".to_owned()
        } else {
            "Una domanda?".to_owned()
        };
        Ok(Box::new(Events(
            [
                LlmEvent::Started {
                    model: "claude-sonnet-5-5".into(),
                    request_id: None,
                },
                LlmEvent::TextDelta { block: 0, text },
                LlmEvent::Finished {
                    stop_reason: StopReason::EndTurn,
                    usage: Usage {
                        input_tokens: 10,
                        output_tokens: 10,
                        ..Usage::default()
                    },
                },
            ]
            .into(),
        )))
    }
}

fn manifest(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path)
}

async fn render(stem: &str) -> String {
    let text = std::fs::read_to_string(manifest(&format!(
        "tests/fixtures/tutor_golden/{stem}.cases.json"
    )))
    .unwrap();
    let suite = Suite::parse(&format!("tutor/{stem}"), &text).unwrap();
    let provider = Arc::new(Recorder {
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
    run_suites(
        provider.clone(),
        provider.clone(),
        &models,
        &[suite],
        &opts,
        "golden",
    )
    .await;
    let requests = provider.requests.lock().unwrap();
    let mut out = String::new();
    for (i, r) in requests
        .iter()
        .filter(|r| r.role == LlmRole::Tutor)
        .enumerate()
    {
        let _ = writeln!(out, "=== request {i}\n{r:#?}");
    }
    assert!(!out.is_empty(), "no Tutor request was recorded for {stem}");
    out
}

#[tokio::test]
async fn existing_tutor_suites_send_the_same_context_as_before_the_modes() {
    for stem in [
        "conversation",
        "english",
        "request-lesson",
        "starting-point",
        "tools",
    ] {
        let got = render(stem).await;
        let path = manifest(&format!("tests/fixtures/tutor_golden/{stem}.golden.txt"));
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            std::fs::write(&path, &got).unwrap();
            continue;
        }
        let want = std::fs::read_to_string(&path)
            .unwrap_or_else(|_| panic!("missing golden {}", path.display()));
        assert!(got == want, "the Tutor request of suite {stem} changed");
    }
}
