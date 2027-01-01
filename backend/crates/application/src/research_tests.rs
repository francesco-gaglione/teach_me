//! The Researcher: the `research` job handler and the resources use cases,
//! over in-memory fakes and a scripted model. No test calls a real model.

use std::sync::Arc;
use std::time::Duration;

use domain::llm::{
    LlmError, LlmEvent, MessageRole as R, OutputFormat, Part, StopReason, ToolDef, Usage,
};
use domain::{
    Job, JobErrorCode, JobKind, JobResult, JobStatus, Mission, MissionContent, ResearchInfo,
    ResourceKind, ResourceRepository, TopicEventPayload, TopicId, TopicResources, TopicState,
};
use serde_json::{Value, json};
use time::macros::datetime;
use uuid::Uuid;

use crate::chat_tests::{Fixture, SLOW, fixture_with};
use crate::error::{AppError, ConflictReason};
use crate::fakes::Step;
use crate::{
    JobRunner, JobSettings, ResearchSettings, ResearcherPrompts, ResourceService, RunResearch,
};

const BOOK: &str = "https://doc.rust-lang.org/book/";
const AXUM: &str = "https://docs.rs/axum/latest/axum/";
const FORUM: &str = "https://users.rust-lang.org/";

async fn fixture(scripts: Vec<Vec<Step>>) -> Fixture {
    fixture_with(scripts, SLOW, 4, |llm| llm).await
}

impl Fixture {
    /// The topic has a confirmed mission and is being researched, as after
    /// the first confirmation.
    fn researching(&self) {
        let mut s = self.repo.0.lock().unwrap();
        let at = datetime!(2026-11-08 10:00:00 UTC);
        let content = MissionContent::parse(
            "Voglio leggere codice axum",
            "Programmo in Kotlin; di Rust ho letto solo i primi capitoli",
            &["Leggo un servizio axum".to_owned()],
            &["30 minuti al giorno".to_owned()],
            &[],
        )
        .unwrap();
        let mut mission = Mission::draft(self.topic, 2, content, at);
        mission.confirm(at).unwrap();
        s.missions.push(mission);
        s.topics
            .iter_mut()
            .find(|t| t.id == self.topic)
            .unwrap()
            .state = TopicState::Researching;
    }

    fn handler(&self, settings: ResearchSettings) -> Arc<RunResearch> {
        Arc::new(RunResearch::new(
            self.repo.clone(),
            self.repo.clone(),
            self.repo.clone(),
            self.repo.clone(),
            self.events.clone(),
            self.llm.clone(),
            ResearcherPrompts::embedded(),
            self.clock.clone(),
            Arc::new(crate::fakes::SeqIds::default()),
            settings,
        ))
    }

    /// Queues a research job and runs it to its end.
    async fn research(&self, settings: ResearchSettings) -> Job {
        self.enqueue(self.topic).await;
        let runner = JobRunner::new(
            self.jobs.clone(),
            JobSettings {
                max_concurrent: 1,
                job_timeout: Duration::from_secs(30),
                max_attempts: 3,
                store_retry_delay: Duration::from_millis(1),
            },
        )
        .with_handler(JobKind::Research, self.handler(settings));
        assert!(runner.run_next().await.unwrap());
        self.stored_job(self.topic)
    }

    fn sources(&self) -> TopicResources {
        let s = self.repo.0.lock().unwrap();
        s.resources
            .iter()
            .find(|(t, _)| *t == self.topic)
            .map_or_default(|(_, r)| r.clone())
    }

    fn topic_state(&self) -> TopicState {
        self.repo
            .0
            .lock()
            .unwrap()
            .topics
            .iter()
            .find(|t| t.id == self.topic)
            .unwrap()
            .state
    }

    /// `step` of every progress report published, in order, without repeats.
    fn steps(&self) -> Vec<String> {
        let mut steps: Vec<String> = Vec::new();
        for e in self.events.snapshot() {
            if let TopicEventPayload::JobUpdated(j) = e.payload
                && let Some(p) = j.progress
                && steps.last() != Some(&p.step)
            {
                steps.push(p.step);
            }
        }
        steps
    }

    fn messages(&self) -> Vec<String> {
        self.events
            .snapshot()
            .into_iter()
            .filter_map(|e| match e.payload {
                TopicEventPayload::JobUpdated(j) => j.progress.and_then(|p| p.message),
                _ => None,
            })
            .collect()
    }
}

fn resource(url: &str) -> Value {
    json!({
        "kind": "knowledge", "source_type": "documentation", "title": "The Rust Book",
        "url": url, "language": "en",
        "annotation": "Il libro ufficiale del team di Rust.", "use_for": "capire ownership"
    })
}

fn answer(resources: &[Value], skipped: bool) -> String {
    json!({
        "resources": resources,
        "gaps": [{ "area": "Migrazioni", "note": "Solo post datati." }],
        "communities_skipped": skipped
    })
    .to_string()
}

/// One search with `urls` as results, then the final text.
fn searched(query: &str, urls: &[&str], text: String) -> Vec<Step> {
    let mut steps = search_steps(query, urls);
    steps.push(Step::Event(LlmEvent::TextDelta { block: 5, text }));
    steps
}

fn search_steps(query: &str, urls: &[&str]) -> Vec<Step> {
    vec![
        Step::Event(LlmEvent::ServerToolUse {
            block: 0,
            name: "web_search".into(),
            input: json!({ "query": query }),
        }),
        Step::Event(LlmEvent::ProviderBlock {
            block: 0,
            provider: "anthropic".into(),
            payload: json!({ "type": "server_tool_use", "id": "srv_1", "name": "web_search",
                             "input": { "query": query } }),
        }),
        Step::Event(LlmEvent::ServerSearchResults {
            block: 1,
            urls: urls.iter().map(|u| (*u).to_owned()).collect(),
        }),
        Step::Event(LlmEvent::ProviderBlock {
            block: 1,
            provider: "anthropic".into(),
            payload: json!({ "type": "web_search_tool_result", "tool_use_id": "srv_1", "content": [] }),
        }),
        Step::Event(LlmEvent::Usage(Usage {
            web_searches: 1,
            ..Usage::default()
        })),
    ]
}

fn paused(mut steps: Vec<Step>) -> Vec<Step> {
    steps.push(Step::Event(LlmEvent::Finished {
        stop_reason: StopReason::PauseTurn,
        usage: Usage::default(),
    }));
    steps
}

fn text(text: String) -> Vec<Step> {
    vec![Step::Event(LlmEvent::TextDelta { block: 0, text })]
}

#[tokio::test]
async fn a_research_stores_the_sources_readies_the_topic_and_reports_each_step() {
    let reply = answer(&[resource("https://DOC.rust-lang.org/book#intro")], false);
    let f = fixture(vec![searched(
        "rust ownership",
        &[BOOK, AXUM],
        format!("```json\n{reply}\n```"),
    )])
    .await;
    f.researching();

    let job = f.research(ResearchSettings::default()).await;

    assert_eq!(job.status, JobStatus::Succeeded);
    assert_eq!(
        job.result,
        Some(JobResult::Research {
            resource_count: 1,
            gap_count: 1
        })
    );
    let stored = f.sources();
    assert_eq!(stored.resources.len(), 1);
    // The stored URL is the one the search returned, not the model's spelling.
    assert_eq!(stored.resources[0].url.as_deref(), Some(BOOK));
    assert_eq!(
        stored.resources[0].domain().as_deref(),
        Some("doc.rust-lang.org")
    );
    assert_eq!(stored.gaps[0].area, "Migrazioni");
    assert_eq!(
        stored.research,
        Some(ResearchInfo {
            job_id: job.id,
            mission_version: 2,
            finished_at: stored.research.unwrap().finished_at
        })
    );
    assert_eq!(f.topic_state(), TopicState::Ready);

    // The topic change is announced before the job is reported as done.
    let kinds = f.kinds();
    let ready = kinds.iter().position(|k| k == "topic:ready").unwrap();
    let done = kinds
        .iter()
        .position(|k| k == "job:research:succeeded")
        .unwrap();
    assert!(ready < done, "{kinds:?}");

    assert_eq!(
        f.steps(),
        ["planning", "searching", "reading", "evaluating", "saving"]
    );
    let messages = f.messages();
    assert!(
        messages.contains(&"Ho cercato: rust ownership".to_owned()),
        "{messages:?}"
    );
    assert!(messages.iter().all(|m| m.chars().count() <= 80));

    // One call: the brief, the search tool, a plain-text answer.
    let requests = f.requests();
    assert_eq!(requests.len(), 1);
    let req = &requests[0];
    assert_eq!(req.trace_label, "researcher.search");
    assert_eq!(req.output, OutputFormat::Text);
    assert_eq!(
        req.tools,
        [ToolDef::ServerWebSearch {
            max_uses: 4,
            allowed_domains: vec![],
            blocked_domains: vec![]
        }]
    );
    assert_eq!(req.system.len(), 2);
    assert!(req.system[0].cache_breakpoint && !req.system[1].cache_breakpoint);
    let context = &req.system[1].text;
    assert!(context.contains("Voglio leggere codice axum"), "{context}");
    assert!(context.contains("versione 2"));
    assert!(context.contains("2026-11-08"));
    assert!(context.contains("al massimo 4 ricerche"));
    assert!(
        context.contains(
            "Punto di partenza: Programmo in Kotlin; di Rust ho letto solo i primi capitoli\n"
        ),
        "{context}"
    );
    assert!(
        context.contains("Nessuna."),
        "no preferences and no sources yet"
    );
}

#[tokio::test]
async fn a_mission_without_starting_point_reaches_the_researcher_as_undeclared() {
    let f = fixture(vec![text(answer(&[], false))]).await;
    f.researching();
    {
        // A mission saved before contract v1.2.
        let mut s = f.repo.0.lock().unwrap();
        let m = &mut s.missions[0];
        m.content = MissionContent::parse_stored(
            m.content.why(),
            None,
            m.content.success_criteria(),
            &[],
            &[],
        )
        .unwrap();
    }
    f.research(ResearchSettings::default()).await;
    let context = &f.requests()[0].system[1].text;
    assert!(
        context.contains("Punto di partenza: non dichiarato\n"),
        "{context}"
    );
    assert!(!context.contains("{{"), "{context}");
}

#[tokio::test]
async fn the_search_budget_comes_from_the_settings() {
    let f = fixture(vec![text(answer(&[], false))]).await;
    f.researching();
    // An empty list without gaps is invalid; this only inspects the request.
    f.research(ResearchSettings {
        max_searches: 7,
        ..ResearchSettings::default()
    })
    .await;
    let req = &f.requests()[0];
    assert!(matches!(
        req.tools[0],
        ToolDef::ServerWebSearch { max_uses: 7, .. }
    ));
    assert!(req.system[1].text.contains("al massimo 7 ricerche"));
}

#[tokio::test]
async fn a_paused_turn_is_continued_and_all_urls_seen_along_the_way_count() {
    let reply = answer(&[resource(BOOK), resource(AXUM)], false);
    let f = fixture(vec![
        paused(search_steps("rust book", &[BOOK])),
        searched("axum docs", &[AXUM], reply),
    ])
    .await;
    f.researching();

    let job = f.research(ResearchSettings::default()).await;

    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_eq!(f.sources().resources.len(), 2);
    let requests = f.requests();
    assert_eq!(requests.len(), 2);
    let second = &requests[1];
    // Same tool, with the searches already made taken off the ceiling.
    assert!(matches!(
        second.tools[0],
        ToolDef::ServerWebSearch { max_uses: 3, .. }
    ));
    assert_eq!(second.messages.len(), 2);
    let last = second.messages.last().unwrap();
    assert_eq!(
        last.role,
        R::Assistant,
        "no user message after a paused turn"
    );
    assert!(last.parts.iter().any(|p| matches!(
        p,
        Part::ProviderBlock { payload, .. } if payload["type"] == "web_search_tool_result"
    )));
    assert_eq!(
        f.steps(),
        [
            "planning",
            "searching",
            "reading",
            "searching",
            "reading",
            "evaluating",
            "saving"
        ]
    );
    assert_eq!(
        f.messages()
            .iter()
            .filter(|m| m.starts_with("Ho cercato"))
            .count(),
        2
    );
}

#[tokio::test]
async fn a_turn_that_keeps_pausing_fails_with_timeout_after_the_cap() {
    let scripts = (0..8).map(|_| paused(search_steps("q", &[BOOK]))).collect();
    let f = fixture(scripts).await;
    f.researching();

    let job = f
        .research(ResearchSettings {
            max_searches: 100,
            ..ResearchSettings::default()
        })
        .await;

    assert_eq!(job.error.unwrap().code, JobErrorCode::Timeout);
    assert_eq!(
        f.requests().len(),
        6,
        "the first call and five continuations"
    );
    assert_eq!(f.topic_state(), TopicState::Researching);
}

#[tokio::test]
async fn an_invented_url_is_repaired_once_with_structured_output_and_no_tools() {
    let bad = answer(&[resource("https://invented.example.org/x")], false);
    let good = answer(&[resource(BOOK)], false);
    let f = fixture(vec![searched("q", &[BOOK], bad), text(good)]).await;
    f.researching();

    let job = f.research(ResearchSettings::default()).await;

    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_eq!(f.sources().resources[0].url.as_deref(), Some(BOOK));
    let requests = f.requests();
    assert_eq!(requests.len(), 2);
    let repair = &requests[1];
    assert_eq!(repair.trace_label, "researcher.repair");
    assert_eq!(repair.tools.len(), 0);
    assert!(
        matches!(&repair.output, OutputFormat::JsonSchema { name, .. } if name == "researcher_output")
    );
    let Part::Text(prompt) = &repair.messages[0].parts[0] else {
        panic!("the repair is asked in plain text");
    };
    assert!(prompt.contains("invented.example.org"), "the text to fix");
    assert!(prompt.contains("resources[0].url"), "the problem");
    assert!(prompt.contains(BOOK), "the allowed URLs");
}

#[tokio::test]
async fn an_answer_that_stays_invalid_after_the_repair_fails_with_invalid_output() {
    let bad = answer(&[resource("https://invented.example.org/x")], false);
    let f = fixture(vec![
        searched("q", &[BOOK], bad.clone()),
        text(bad),
        // Never reached: one repair only.
        text(answer(&[resource(BOOK)], false)),
    ])
    .await;
    f.researching();

    let job = f.research(ResearchSettings::default()).await;

    let error = job.error.unwrap();
    assert_eq!(error.code, JobErrorCode::InvalidOutput);
    assert_eq!(error.code.as_str(), "invalid_output");
    assert_eq!(f.requests().len(), 2);
    assert_eq!(f.topic_state(), TopicState::Researching);
    assert_eq!(f.sources(), TopicResources::default());
}

#[tokio::test]
async fn unparsable_text_goes_to_the_repair_too() {
    let good = answer(&[resource(BOOK)], false);
    let f = fixture(vec![
        searched("q", &[BOOK], "Ho trovato delle fonti ottime!".into()),
        text(good),
    ])
    .await;
    f.researching();
    let job = f.research(ResearchSettings::default()).await;
    assert_eq!(job.status, JobStatus::Succeeded);
}

#[tokio::test]
async fn communities_are_dropped_when_the_person_does_not_want_them() {
    let community = json!({
        "kind": "community", "source_type": "forum", "title": "Rust Users",
        "url": FORUM, "language": "en", "annotation": "Moderato.", "use_for": "domande pratiche"
    });
    let reply = answer(&[resource(BOOK), community], true);
    let f = fixture(vec![searched("q", &[BOOK, FORUM], reply)]).await;
    f.researching();

    f.research(ResearchSettings::default()).await;

    let stored = f.sources();
    assert!(stored.communities_skipped);
    assert_eq!(stored.resources.len(), 1);
    assert_eq!(stored.resources[0].kind, ResourceKind::Knowledge);
}

#[tokio::test]
async fn a_new_research_replaces_the_set_keeps_a_ready_topic_ready_and_sees_the_old_sources() {
    // First research.
    let first = answer(&[resource(BOOK)], false);
    let second = answer(&[resource(BOOK), resource(AXUM)], false);
    let f = fixture(vec![
        searched("q1", &[BOOK], first),
        // The second run finds only AXUM and keeps the existing BOOK.
        searched("q2", &[AXUM], second),
    ])
    .await;
    f.researching();
    f.research(ResearchSettings::default()).await;
    assert_eq!(f.topic_state(), TopicState::Ready);
    let events_before = f.kinds().iter().filter(|k| *k == "topic:ready").count();

    let service = ResourceService::new(
        f.repo.clone(),
        f.repo.clone(),
        f.repo.clone(),
        f.jobs.clone(),
    );
    let queued = service
        .start_research(domain::UserId::OWNER, f.topic)
        .await
        .unwrap();
    assert_eq!(queued.kind, JobKind::Research);
    let runner = JobRunner::new(f.jobs.clone(), JobSettings::default())
        .with_handler(JobKind::Research, f.handler(ResearchSettings::default()));
    assert!(runner.run_next().await.unwrap());

    let stored = f.sources();
    assert_eq!(stored.resources.len(), 2);
    assert_eq!(f.topic_state(), TopicState::Ready);
    assert_eq!(
        f.kinds().iter().filter(|k| *k == "topic:ready").count(),
        events_before,
        "a ready topic is not announced again"
    );
    let context = &f.requests()[1].system[1].text;
    assert!(
        context.contains(&format!(
            "- [knowledge] The Rust Book — {BOOK} — capire ownership"
        )),
        "{context}"
    );
    let view = service.get(domain::UserId::OWNER, f.topic).await.unwrap();
    assert_eq!(view.job.unwrap().id, queued.id);
    assert_eq!(view.resources.len(), 2);
}

#[tokio::test]
async fn model_failures_become_job_errors_and_leave_the_sources_alone() {
    for (error, code) in [
        (
            LlmError::RateLimited { retry_after: None },
            JobErrorCode::RateLimited,
        ),
        (LlmError::Timeout, JobErrorCode::Timeout),
        (LlmError::Unavailable, JobErrorCode::UpstreamFailed),
        (LlmError::Authentication, JobErrorCode::LlmKeyRejected),
        (LlmError::CreditExhausted, JobErrorCode::LlmCreditExhausted),
        (LlmError::InvalidRequest("x".into()), JobErrorCode::Internal),
    ] {
        let f = fixture(vec![]).await;
        f.researching();
        f.llm.start_errors.lock().unwrap().push_back(error.clone());
        let job = f.research(ResearchSettings::default()).await;
        assert_eq!(job.error.unwrap().code, code, "{error:?}");
        assert_eq!(f.topic_state(), TopicState::Researching);
        assert_eq!(f.sources(), TopicResources::default());
    }
}

#[tokio::test]
async fn a_refused_answer_fails_the_job() {
    let f = fixture(vec![vec![Step::Event(LlmEvent::Finished {
        stop_reason: StopReason::Refusal,
        usage: Usage::default(),
    })]])
    .await;
    f.researching();
    let job = f.research(ResearchSettings::default()).await;
    assert_eq!(job.error.unwrap().code, JobErrorCode::UpstreamFailed);
}

#[tokio::test]
async fn a_storage_failure_while_saving_is_internal_and_the_topic_does_not_move() {
    let f = fixture(vec![searched(
        "q",
        &[BOOK],
        answer(&[resource(BOOK)], false),
    )])
    .await;
    f.researching();
    f.repo.0.lock().unwrap().fail_replace = true;
    let job = f.research(ResearchSettings::default()).await;
    assert_eq!(job.error.unwrap().code, JobErrorCode::Internal);
    assert_eq!(f.topic_state(), TopicState::Researching);
}

#[tokio::test]
async fn asking_for_a_research_needs_a_confirmed_mission_and_no_active_research() {
    let f = fixture(vec![]).await;
    let service = ResourceService::new(
        f.repo.clone(),
        f.repo.clone(),
        f.repo.clone(),
        f.jobs.clone(),
    );
    assert!(matches!(
        service.start_research(domain::UserId::OWNER, f.topic).await,
        Err(AppError::Conflict(ConflictReason::NoConfirmedMission))
    ));
    assert!(matches!(
        service
            .start_research(domain::UserId::OWNER, TopicId::new(Uuid::from_u128(999)))
            .await,
        Err(AppError::NotFound)
    ));

    f.researching();
    let job = service
        .start_research(domain::UserId::OWNER, f.topic)
        .await
        .unwrap();
    assert_eq!(job.status, JobStatus::Queued);
    assert!(f.kinds().contains(&"job:research:queued".to_owned()));
    assert!(matches!(
        service.start_research(domain::UserId::OWNER, f.topic).await,
        Err(AppError::Conflict(ConflictReason::JobActive))
    ));
}

#[tokio::test]
async fn an_unresearched_topic_has_an_empty_view_and_no_job() {
    let f = fixture(vec![]).await;
    let service = ResourceService::new(
        f.repo.clone(),
        f.repo.clone(),
        f.repo.clone(),
        f.jobs.clone(),
    );
    let view = service.get(domain::UserId::OWNER, f.topic).await.unwrap();
    assert!(view.resources.is_empty() && view.gaps.is_empty());
    assert!(view.research.is_none() && view.job.is_none() && !view.communities_skipped);
    assert!(matches!(
        service
            .get(domain::UserId::OWNER, TopicId::new(Uuid::from_u128(999)))
            .await,
        Err(AppError::NotFound)
    ));
    // Keeps the trait in scope for the helper above.
    let _ = f.repo.get(f.topic).await.unwrap();
}

fn paused_after(searches: u32, mut steps: Vec<Step>) -> Vec<Step> {
    steps.push(Step::Event(LlmEvent::Finished {
        stop_reason: StopReason::PauseTurn,
        usage: Usage {
            web_searches: searches,
            ..Usage::default()
        },
    }));
    steps
}

#[tokio::test]
async fn the_search_budget_is_carried_over_paused_turns_and_never_exceeded() {
    let f = fixture(vec![
        paused_after(1, search_steps("q1", &[BOOK])),
        paused_after(1, search_steps("q2", &[AXUM])),
        // Budget spent: the paused turn is not continued; the repair gets the
        // last word.
        text(answer(&[resource(BOOK)], false)),
    ])
    .await;
    f.researching();

    let job = f
        .research(ResearchSettings {
            max_searches: 2,
            ..ResearchSettings::default()
        })
        .await;

    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let requests = f.requests();
    assert_eq!(requests.len(), 3);
    let uses = |i: usize| match requests[i].tools.first() {
        Some(ToolDef::ServerWebSearch { max_uses, .. }) => Some(*max_uses),
        _ => None,
    };
    assert_eq!((uses(0), uses(1)), (Some(2), Some(1)));
    assert_eq!(requests[2].trace_label, "researcher.repair");
    assert_eq!(requests[2].tools.len(), 0, "no more searching");
}

#[tokio::test]
async fn whether_communities_are_wanted_is_the_models_call_in_v1() {
    // Documents a known limit: with the flag false a community is stored, even
    // if the person opted out (the flag comes from the model, not from code).
    let community = json!({
        "kind": "community", "source_type": "forum", "title": "Rust Users",
        "url": FORUM, "language": "en", "annotation": "Moderato.", "use_for": "domande pratiche"
    });
    let reply = answer(&[resource(BOOK), community], false);
    let f = fixture(vec![searched("q", &[BOOK, FORUM], reply)]).await;
    f.researching();

    f.research(ResearchSettings::default()).await;

    let stored = f.sources();
    assert!(!stored.communities_skipped);
    assert_eq!(stored.resources.len(), 2);
    assert_eq!(stored.resources[1].kind, ResourceKind::Community);
}

#[tokio::test]
async fn a_research_never_touches_the_uploaded_documents_and_the_model_sees_their_index() {
    use crate::document_tests::{section, seed_ready_document};
    let reply = answer(&[resource(BOOK)], false);
    let second_reply = answer(&[resource(AXUM)], false);
    let f = fixture(vec![
        searched("rust ownership", &[BOOK], format!("```json\n{reply}\n```")),
        searched("axum", &[AXUM], format!("```json\n{second_reply}\n```")),
    ])
    .await;
    f.researching();
    let (doc_id, resource_id) = seed_ready_document(
        &f,
        1,
        "Rust in Action",
        vec!["testo".into(); 30],
        vec![section("s1", "1 Intro", 1, 1, 30)],
    );
    let handler = Arc::new(
        RunResearch::new(
            f.repo.clone(),
            f.repo.clone(),
            f.repo.clone(),
            f.repo.clone(),
            f.events.clone(),
            f.llm.clone(),
            ResearcherPrompts::embedded(),
            f.clock.clone(),
            Arc::new(crate::fakes::SeqIds::default()),
            ResearchSettings::default(),
        )
        .with_documents(f.repo.clone()),
    );
    f.enqueue(f.topic).await;
    let runner = JobRunner::new(
        f.jobs.clone(),
        JobSettings {
            max_concurrent: 1,
            job_timeout: Duration::from_secs(30),
            max_attempts: 3,
            store_retry_delay: Duration::from_millis(1),
        },
    )
    .with_handler(JobKind::Research, handler);
    assert!(runner.run_next().await.unwrap());

    let job = f.stored_job(f.topic);
    // The count is of web sources only.
    assert_eq!(
        job.result,
        Some(JobResult::Research {
            resource_count: 1,
            gap_count: 1
        })
    );
    let stored = f.sources();
    assert_eq!(stored.resources.len(), 2);
    assert_eq!(stored.resources[0].id, resource_id, "documents come first");
    assert_eq!(stored.resources[0].document_id, Some(doc_id));
    assert_eq!(stored.resources[1].url.as_deref(), Some(BOOK));

    // A second research replaces the web sources again; the document stays.
    f.repo.0.lock().unwrap().jobs.clear();
    f.enqueue(f.topic).await;
    assert!(runner.run_next().await.unwrap());
    let again = f.sources();
    assert_eq!(again.resources.len(), 2);
    assert_eq!(again.resources[0].id, resource_id);
    assert_eq!(again.resources[1].url.as_deref(), Some(AXUM));

    // The index is in the brief, and the document is not among "saved sources".
    let requests = f.requests();
    let context = &requests[0].system[1].text;
    assert!(context.contains("## Documenti caricati"), "{context}");
    assert!(context.contains("\"Rust in Action\" · 30 pagine · en"));
    assert!(context.contains("- 1 Intro (pp. 1-30)"));
    assert!(!context.contains("[document]"));
    let second = &requests[1].system[1].text;
    assert!(second.contains(BOOK), "the web source is listed for reuse");
}

// ---- the skill_decomposition job that follows a research ----

fn skills_output(first_name: &str) -> String {
    let skill = |i: usize, name: &str| json!({"key": format!("k{i}"), "name": name, "description": "Answer one question about it."});
    let mut skills = vec![skill(0, first_name)];
    skills.extend((1..6).map(|i| skill(i, &format!("Predict outcome {i}"))));
    json!({"structure": "flat", "skills": skills, "branches": [], "record_assignments": []})
        .to_string()
}

impl Fixture {
    fn skills_handler(&self) -> Arc<crate::RunSkillDecomposition> {
        Arc::new(crate::RunSkillDecomposition::new(
            self.repo.clone(),
            self.repo.clone(),
            self.repo.clone(),
            self.repo.clone(),
            self.events.clone(),
            crate::SkillDecomposer::new(self.llm.clone(), crate::prompts::skill_prompts()),
            self.clock.clone(),
        ))
    }

    /// A runner with the research handler (which queues the decomposition)
    /// and, when `with_skills`, the decomposition handler.
    fn research_runner(&self, with_skills: bool) -> JobRunner {
        let research = Arc::new(
            RunResearch::new(
                self.repo.clone(),
                self.repo.clone(),
                self.repo.clone(),
                self.repo.clone(),
                self.events.clone(),
                self.llm.clone(),
                ResearcherPrompts::embedded(),
                self.clock.clone(),
                Arc::new(crate::fakes::SeqIds::default()),
                ResearchSettings::default(),
            )
            .with_skill_decomposition(self.jobs.clone()),
        );
        let runner = JobRunner::new(
            self.jobs.clone(),
            JobSettings {
                max_concurrent: 1,
                job_timeout: Duration::from_secs(30),
                max_attempts: 3,
                store_retry_delay: Duration::from_millis(1),
            },
        )
        .with_handler(JobKind::Research, research);
        if with_skills {
            runner.with_handler(JobKind::SkillDecomposition, self.skills_handler())
        } else {
            runner
        }
    }

    fn jobs_of(&self, kind: JobKind) -> Vec<Job> {
        let s = self.repo.0.lock().unwrap();
        let mut jobs: Vec<Job> = s.jobs.iter().filter(|j| j.kind == kind).cloned().collect();
        jobs.sort_by_key(|j| (j.created_at, j.id));
        jobs
    }

    fn skills_state(&self) -> domain::SkillsState {
        let s = self.repo.0.lock().unwrap();
        s.topics
            .iter()
            .find(|t| t.id == self.topic)
            .unwrap()
            .skills_state
    }

    fn set_mode(&self, mode: domain::TopicMode) {
        let mut s = self.repo.0.lock().unwrap();
        s.topics
            .iter_mut()
            .find(|t| t.id == self.topic)
            .unwrap()
            .tutoring_mode = mode;
    }

    fn stored_skill_count(&self) -> usize {
        let s = self.repo.0.lock().unwrap();
        s.skill_trees
            .iter()
            .filter(|(t, _)| *t == self.topic)
            .flat_map(|(_, b)| b.iter())
            .map(|b| b.skills.len())
            .sum()
    }

    fn skill_event_kinds(&self) -> Vec<String> {
        self.kinds()
            .into_iter()
            .filter(|k| k.starts_with("skills_"))
            .collect()
    }
}

fn research_script() -> Vec<Step> {
    let reply = answer(&[resource("https://DOC.rust-lang.org/book#intro")], false);
    searched(
        "rust ownership",
        &[BOOK, AXUM],
        format!("```json\n{reply}\n```"),
    )
}

#[tokio::test]
async fn a_finished_research_queues_the_decomposition_and_the_topic_shows_generating() {
    let f = fixture(vec![research_script()]).await;
    f.researching();
    f.enqueue(f.topic).await;
    let runner = f.research_runner(false);
    assert!(runner.run_next().await.unwrap());

    let queued = f.jobs_of(JobKind::SkillDecomposition);
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].status, JobStatus::Queued);
    assert_eq!(f.skills_state(), domain::SkillsState::Generating);
    // The research is done and stays done: only the skills are pending.
    assert_eq!(f.topic_state(), TopicState::Ready);
    assert_eq!(f.jobs_of(JobKind::Research)[0].status, JobStatus::Succeeded);
    assert!(
        f.kinds()
            .contains(&"job:skill_decomposition:queued".to_owned())
    );

    // The map says which job is generating it.
    let skills = crate::SkillService::new(
        f.repo.clone(),
        f.repo.clone(),
        f.events.clone(),
        f.clock.clone(),
    )
    .with_jobs(f.jobs.clone());
    let map = skills.map(domain::UserId::OWNER, f.topic).await.unwrap();
    assert_eq!(map.status, crate::MapStatus::Generating);
    assert_eq!(map.job_id, Some(queued[0].id));
}

#[tokio::test]
async fn in_socratic_mode_the_decomposition_is_proposed_and_announced_to_confirm() {
    let f = fixture(vec![
        research_script(),
        text(skills_output("Predict outcome 0")),
    ])
    .await;
    f.researching();
    f.set_mode(domain::TopicMode::Socratic);
    f.enqueue(f.topic).await;
    let runner = f.research_runner(true);
    assert!(runner.run_next().await.unwrap());
    assert!(runner.run_next().await.unwrap());

    let job = f.jobs_of(JobKind::SkillDecomposition).remove(0);
    assert_eq!(job.status, JobStatus::Succeeded);
    assert_eq!(job.result, Some(JobResult::Empty));
    assert_eq!(f.skills_state(), domain::SkillsState::Proposed);
    assert_eq!(f.stored_skill_count(), 6);
    assert_eq!(f.skill_event_kinds(), ["skills_proposed"]);
    // The prompt of the variant for a topic with no skills, from the saved mission.
    let requests = f.requests();
    assert_eq!(requests[1].trace_label, "skills.decompose");
    assert!(
        requests[1].system[1]
            .text
            .contains("Voglio leggere codice axum")
    );
    assert!(
        f.steps()
            .ends_with(&["decomposing".to_owned(), "saving".to_owned()])
    );
    assert!(f.messages().iter().all(|m| m.chars().count() <= 80));
    // The topic change comes before the event that asks the app to re-read.
    let kinds = f.kinds();
    let topic = kinds.iter().rposition(|k| k.starts_with("topic:")).unwrap();
    let proposed = kinds.iter().position(|k| k == "skills_proposed").unwrap();
    assert!(topic < proposed, "{kinds:?}");
}

#[tokio::test]
async fn in_standard_mode_the_decomposition_is_saved_with_no_one_asked_to_confirm() {
    let f = fixture(vec![
        research_script(),
        text(skills_output("Predict outcome 0")),
    ])
    .await;
    f.researching();
    f.set_mode(domain::TopicMode::Standard);
    f.enqueue(f.topic).await;
    let runner = f.research_runner(true);
    assert!(runner.run_next().await.unwrap());
    assert!(runner.run_next().await.unwrap());

    // Stays `proposed` (folders-topics.md section 1): switching to socratic
    // later goes straight to the confirmation.
    assert_eq!(f.skills_state(), domain::SkillsState::Proposed);
    assert_eq!(f.stored_skill_count(), 6);
    assert_eq!(f.skill_event_kinds(), ["skills_proposed"]);
}

#[tokio::test]
async fn warnings_are_logged_and_counted_in_the_saving_step() {
    // A name that starts with a vague verb survives the repair: accepted, flagged.
    let vague = skills_output("Understand lifetimes");
    let f = fixture(vec![research_script(), text(vague.clone()), text(vague)]).await;
    f.researching();
    f.enqueue(f.topic).await;
    let runner = f.research_runner(true);
    assert!(runner.run_next().await.unwrap());
    assert!(runner.run_next().await.unwrap());

    assert_eq!(
        f.jobs_of(JobKind::SkillDecomposition)[0].status,
        JobStatus::Succeeded
    );
    assert_eq!(f.skills_state(), domain::SkillsState::Proposed);
    let messages = f.messages();
    assert!(
        messages.iter().any(|m| m.contains("1 da rivedere")),
        "{messages:?}"
    );
}

#[tokio::test]
async fn a_failed_decomposition_leaves_the_research_intact_and_can_be_retried() {
    let bad = json!({"structure": "flat", "skills": [], "branches": [], "record_assignments": []})
        .to_string();
    let f = fixture(vec![
        research_script(),
        text(bad.clone()),
        text(bad),
        text(skills_output("Predict outcome 0")),
    ])
    .await;
    f.researching();
    f.enqueue(f.topic).await;
    let runner = f.research_runner(true);
    assert!(runner.run_next().await.unwrap());
    assert!(runner.run_next().await.unwrap());

    let failed = f.jobs_of(JobKind::SkillDecomposition).remove(0);
    assert_eq!(failed.status, JobStatus::Failed);
    assert_eq!(
        failed.error.as_ref().unwrap().code,
        JobErrorCode::InvalidOutput
    );
    // The research was not undone, and the topic still reads "generating".
    assert_eq!(f.jobs_of(JobKind::Research)[0].status, JobStatus::Succeeded);
    assert_eq!(f.topic_state(), TopicState::Ready);
    assert_eq!(f.sources().resources.len(), 1);
    assert_eq!(f.skills_state(), domain::SkillsState::Generating);
    assert_eq!(f.stored_skill_count(), 0);

    // Retry: same job, a fresh run, and now it works.
    let again = f
        .jobs
        .retry(domain::UserId::OWNER, f.topic, failed.id)
        .await
        .unwrap();
    assert_eq!(again.id, failed.id);
    assert!(runner.run_next().await.unwrap());
    let done = f.jobs_of(JobKind::SkillDecomposition).remove(0);
    assert_eq!(done.status, JobStatus::Succeeded);
    assert_eq!(f.skills_state(), domain::SkillsState::Proposed);
    assert_eq!(f.jobs_of(JobKind::SkillDecomposition).len(), 1);
}

#[tokio::test]
async fn a_provider_error_fails_the_decomposition_with_its_code() {
    let f = fixture(vec![
        research_script(),
        vec![Step::Err(LlmError::Authentication)],
    ])
    .await;
    f.researching();
    f.enqueue(f.topic).await;
    let runner = f.research_runner(true);
    assert!(runner.run_next().await.unwrap());
    assert!(runner.run_next().await.unwrap());

    let job = f.jobs_of(JobKind::SkillDecomposition).remove(0);
    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(job.error.unwrap().code, JobErrorCode::LlmKeyRejected);
    assert_eq!(f.jobs_of(JobKind::Research)[0].status, JobStatus::Succeeded);
    assert_eq!(f.skills_state(), domain::SkillsState::Generating);
}

#[tokio::test]
async fn a_second_research_never_duplicates_or_replaces_the_decomposition() {
    let f = fixture(vec![
        research_script(),
        research_script(),
        text(skills_output("Predict outcome 0")),
        research_script(),
    ])
    .await;
    f.researching();
    f.enqueue(f.topic).await;
    let runner = f.research_runner(false);
    assert!(runner.run_next().await.unwrap());
    // A new research while the decomposition is still queued: one job only.
    f.jobs
        .enqueue(domain::UserId::OWNER, f.topic, JobKind::Research)
        .await
        .unwrap();
    assert!(runner.run_next().await.unwrap());
    assert_eq!(f.jobs_of(JobKind::SkillDecomposition).len(), 1);

    // Once the skills exist, a later research leaves them alone.
    let runner = f.research_runner(true);
    assert!(runner.run_next().await.unwrap());
    assert_eq!(f.skills_state(), domain::SkillsState::Proposed);
    f.jobs
        .enqueue(domain::UserId::OWNER, f.topic, JobKind::Research)
        .await
        .unwrap();
    assert!(runner.run_next().await.unwrap());
    assert_eq!(f.jobs_of(JobKind::SkillDecomposition).len(), 1);
    assert_eq!(f.skills_state(), domain::SkillsState::Proposed);
    assert_eq!(f.requests().len(), 4);
}

// ---- hardening: conditional transitions, stamps, events ----

impl Fixture {
    fn topic_row(&self) -> domain::Topic {
        let s = self.repo.0.lock().unwrap();
        s.topics
            .iter()
            .find(|t| t.id == self.topic)
            .unwrap()
            .clone()
    }

    /// A job service whose owner has no model key, so queueing a model job fails.
    fn keyless_jobs(&self) -> Arc<crate::JobService> {
        let users = crate::fakes::MemUsers::with_owner();
        let keys = Arc::new(crate::LlmKeys::new(
            users,
            Arc::new(crate::fakes::FakeCipher),
        ));
        Arc::new(crate::JobService::new(
            self.repo.clone(),
            self.repo.clone(),
            self.events.clone(),
            self.clock.clone(),
            Arc::new(crate::fakes::SeqIds::default()),
            keys,
        ))
    }

    fn runner_for(&self, handlers: Vec<(JobKind, Arc<dyn crate::JobHandler>)>) -> JobRunner {
        let mut runner = JobRunner::new(
            self.jobs.clone(),
            JobSettings {
                max_concurrent: 1,
                job_timeout: Duration::from_secs(30),
                max_attempts: 3,
                store_retry_delay: Duration::from_millis(1),
            },
        );
        for (kind, handler) in handlers {
            runner = runner.with_handler(kind, handler);
        }
        runner
    }
}

#[tokio::test]
async fn a_failed_enqueue_puts_the_state_back_and_announces_nothing() {
    let f = fixture(vec![research_script()]).await;
    f.researching();
    f.enqueue(f.topic).await;
    let research = Arc::new(
        RunResearch::new(
            f.repo.clone(),
            f.repo.clone(),
            f.repo.clone(),
            f.repo.clone(),
            f.events.clone(),
            f.llm.clone(),
            ResearcherPrompts::embedded(),
            f.clock.clone(),
            Arc::new(crate::fakes::SeqIds::default()),
            ResearchSettings::default(),
        )
        .with_skill_decomposition(f.keyless_jobs()),
    );
    let runner = f.runner_for(vec![(JobKind::Research, research)]);
    assert!(runner.run_next().await.unwrap());

    assert_eq!(f.jobs_of(JobKind::Research)[0].status, JobStatus::Succeeded);
    assert_eq!(f.topic_state(), TopicState::Ready);
    assert_eq!(f.jobs_of(JobKind::SkillDecomposition).len(), 0);
    assert_eq!(f.skills_state(), domain::SkillsState::None);
    assert!(
        !f.kinds().iter().any(|k| k.starts_with("skills_")),
        "{:?}",
        f.kinds()
    );
    // Only the research change was announced, none for the skills.
    assert!(f.events.snapshot().iter().all(|e| !matches!(
        &e.payload,
        TopicEventPayload::TopicUpdated(t) if t.skills_state != domain::SkillsState::None
    )));
}

#[tokio::test]
async fn a_conflict_on_enqueue_still_announces_the_state_that_was_written() {
    let f = fixture(vec![research_script()]).await;
    f.researching();
    // A decomposition job already active while the state still says `none`.
    f.jobs
        .enqueue(domain::UserId::OWNER, f.topic, JobKind::SkillDecomposition)
        .await
        .unwrap();
    f.enqueue(f.topic).await;
    let runner = f.research_runner(false);
    // Runs the research (queued second, but the runner takes the oldest of its kinds).
    assert!(runner.run_next().await.unwrap());

    assert_eq!(f.jobs_of(JobKind::SkillDecomposition).len(), 1);
    assert_eq!(f.skills_state(), domain::SkillsState::Generating);
    assert!(f.events.snapshot().iter().any(|e| matches!(
        &e.payload,
        TopicEventPayload::TopicUpdated(t) if t.skills_state == domain::SkillsState::Generating
    )));
}

#[tokio::test]
async fn the_handler_on_a_confirmed_topic_changes_nothing_and_announces_nothing() {
    let f = fixture(vec![]).await;
    f.researching();
    let confirmed_at = datetime!(2026-11-09 09:00:00 UTC);
    {
        let mut s = f.repo.0.lock().unwrap();
        let t = s.topics.iter_mut().find(|t| t.id == f.topic).unwrap();
        t.skills_state = domain::SkillsState::Confirmed;
        t.skills_version = Some(1);
        t.skills_proposed_at = Some(confirmed_at);
        t.skills_confirmed_at = Some(confirmed_at);
    }
    let before = f.topic_row();
    f.jobs
        .enqueue(domain::UserId::OWNER, f.topic, JobKind::SkillDecomposition)
        .await
        .unwrap();
    let events_before = f.events.snapshot().len();
    let runner = f.runner_for(vec![(JobKind::SkillDecomposition, f.skills_handler())]);
    assert!(runner.run_next().await.unwrap());

    assert_eq!(f.topic_row(), before);
    assert_eq!(f.stored_skill_count(), 0);
    assert_eq!(f.requests().len(), 0, "no model call");
    let new_events: Vec<String> = f.kinds().split_off(events_before);
    assert!(
        new_events.iter().all(|k| k.starts_with("job:")),
        "{new_events:?}"
    );
}

#[tokio::test]
async fn the_saved_decomposition_gets_version_one_and_the_proposal_time() {
    let f = fixture(vec![
        research_script(),
        text(skills_output("Predict outcome 0")),
    ])
    .await;
    f.researching();
    f.enqueue(f.topic).await;
    let runner = f.research_runner(true);
    assert!(runner.run_next().await.unwrap());
    let queued_at = f.topic_row().updated_at;
    assert!(runner.run_next().await.unwrap());

    let t = f.topic_row();
    assert_eq!(t.skills_state, domain::SkillsState::Proposed);
    assert_eq!(t.skills_version, Some(1));
    assert_eq!(
        t.skills_proposed_at,
        Some(domain::Clock::now(f.clock.as_ref()))
    );
    assert_eq!(t.skills_confirmed_at, None);
    assert!(t.updated_at >= queued_at);
}

// ---- a new version after a confirmed mission change ----

fn skill_keys(f: &Fixture) -> Vec<(String, domain::SkillStatus, u8)> {
    let s = f.repo.0.lock().unwrap();
    s.skill_trees
        .iter()
        .filter(|(t, _)| *t == f.topic)
        .flat_map(|(_, b)| b.iter())
        .flat_map(|b| b.skills.iter())
        .map(|k| (k.key.as_str().to_owned(), k.status, k.level.get()))
        .collect()
}

impl Fixture {
    /// Version 1 stored (keys `k0`..`k5`, level 3 on `k1`, 2 on `k5`) and the
    /// topic in `state` with the stamps of a confirmed map.
    fn seed_version_one(&self, state: domain::SkillsState) {
        let drafts = (0..6)
            .map(|i| domain::SkillDraft {
                key: format!("k{i}"),
                name: format!("Old skill {i}"),
                description: "Answer one question about it.".into(),
            })
            .collect();
        let title = domain::TopicTitle::parse("Rust").unwrap();
        let mut branches = domain::SkillTree::flat(&title, drafts)
            .unwrap()
            .branches()
            .to_vec();
        for (i, n) in [(1, 3), (5, 2)] {
            branches[0].skills[i].level = domain::SkillLevel::new(n).unwrap();
            branches[0].skills[i].peak_level = domain::SkillLevel::new(n).unwrap();
        }
        let mut s = self.repo.0.lock().unwrap();
        s.skill_trees.push((self.topic, branches));
        let t = s.topics.iter_mut().find(|t| t.id == self.topic).unwrap();
        t.skills_state = state;
        t.skills_version = Some(1);
        t.skills_proposed_at = Some(datetime!(2026-11-09 09:00:00 UTC));
        t.skills_confirmed_at = Some(datetime!(2026-11-09 09:30:00 UTC));
    }

    /// A confirmed mission (version 2) and an open draft (version 3).
    async fn with_mission_draft(&self) {
        self.researching();
        let content = MissionContent::parse(
            "Voglio anche scrivere test",
            "Programmo in Kotlin",
            &["Scrivo test con tokio".to_owned()],
            &[],
            &[],
        )
        .unwrap();
        domain::MissionRepository::insert_draft(
            self.repo.as_ref(),
            self.topic,
            &content,
            datetime!(2026-11-10 10:00:00 UTC),
            None,
        )
        .await
        .unwrap();
    }

    fn missions_with(&self, jobs: Arc<crate::JobService>) -> crate::MissionService {
        crate::MissionService::new(
            self.repo.clone(),
            self.repo.clone(),
            self.events.clone(),
            self.clock.clone(),
            jobs,
        )
    }

    async fn confirm_draft(&self, jobs: Arc<crate::JobService>) {
        self.missions_with(jobs)
            .confirm(domain::UserId::OWNER, self.topic, Some(3))
            .await
            .unwrap();
    }
}

fn changed_skills_output() -> String {
    let skill = |key: &str, name: &str| json!({"key": key, "name": name, "description": "Answer one question about it."});
    json!({
        "structure": "flat",
        // k1..k4 kept (k1 renamed), n1 new; k0 and k5 dropped.
        "skills": [
            skill("k1", "Reword the borrow rule"),
            skill("k2", "Old skill 2"),
            skill("k3", "Old skill 3"),
            skill("k4", "Old skill 4"),
            skill("n1", "Write a tokio test"),
        ],
        "branches": [],
        "record_assignments": []
    })
    .to_string()
}

#[tokio::test]
async fn a_confirmed_mission_change_regenerates_a_proposed_or_confirmed_map() {
    for from in [
        domain::SkillsState::Proposed,
        domain::SkillsState::Confirmed,
    ] {
        let f = fixture(vec![]).await;
        f.with_mission_draft().await;
        f.seed_version_one(from);
        let before = skill_keys(&f);
        f.confirm_draft(f.jobs.clone()).await;

        assert_eq!(f.skills_state(), domain::SkillsState::Generating);
        let queued = f.jobs_of(JobKind::SkillDecomposition);
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0].status, JobStatus::Queued);
        // The stored skills and version stay until the new version is saved.
        assert_eq!(skill_keys(&f), before);
        assert_eq!(f.topic_row().skills_version, Some(1));
        assert!(f.events.snapshot().iter().any(|e| matches!(
            &e.payload,
            TopicEventPayload::TopicUpdated(t) if t.skills_state == domain::SkillsState::Generating
        )));
        // The map says so, as the contract does: no version, the job set.
        let map = crate::SkillService::new(
            f.repo.clone(),
            f.repo.clone(),
            f.events.clone(),
            f.clock.clone(),
        )
        .with_jobs(f.jobs.clone())
        .map(domain::UserId::OWNER, f.topic)
        .await
        .unwrap();
        assert_eq!(map.status, crate::MapStatus::Generating);
        assert_eq!(map.version, None);
        assert_eq!(map.job_id, Some(queued[0].id));
    }
}

#[tokio::test]
async fn a_mission_change_starts_nothing_without_a_decomposition_or_with_one_running() {
    for state in [domain::SkillsState::None, domain::SkillsState::Generating] {
        let f = fixture(vec![]).await;
        f.with_mission_draft().await;
        f.seed_version_one(state);
        if state == domain::SkillsState::None {
            f.repo.0.lock().unwrap().skill_trees.clear();
        }
        let before = f.topic_row();
        f.confirm_draft(f.jobs.clone()).await;

        assert_eq!(f.jobs_of(JobKind::SkillDecomposition).len(), 0);
        assert_eq!(f.skills_state(), state);
        assert_eq!(f.topic_row().skills_version, before.skills_version);
        assert_eq!(f.kinds(), ["mission_confirmed:3"]);
    }
}

#[tokio::test]
async fn a_mission_change_whose_job_cannot_be_queued_still_confirms_and_restores_the_state() {
    let f = fixture(vec![]).await;
    f.with_mission_draft().await;
    f.seed_version_one(domain::SkillsState::Confirmed);
    f.confirm_draft(f.keyless_jobs()).await;

    assert_eq!(f.jobs_of(JobKind::SkillDecomposition).len(), 0);
    assert_eq!(f.skills_state(), domain::SkillsState::Confirmed);
    assert_eq!(f.kinds(), ["mission_confirmed:3"]);
}

#[tokio::test]
async fn a_conflict_on_a_mission_change_job_leaves_the_state_generating() {
    let f = fixture(vec![]).await;
    f.with_mission_draft().await;
    f.seed_version_one(domain::SkillsState::Proposed);
    f.jobs
        .enqueue(domain::UserId::OWNER, f.topic, JobKind::SkillDecomposition)
        .await
        .unwrap();
    f.confirm_draft(f.jobs.clone()).await;

    // The earlier job is only finishing (or redoing): putting the state back
    // would race with its own redo, so it stays `generating` and no second
    // job is queued. The job's post-save check, or the next read of the map,
    // finishes the work (tests below).
    assert_eq!(f.jobs_of(JobKind::SkillDecomposition).len(), 1);
    assert_eq!(f.skills_state(), domain::SkillsState::Generating);
}

/// The confirmed mission of the topic changes (a new version) after the
/// first `flips_after` reads, as when a person confirms one while the model works.
struct ChangingMission {
    repo: Arc<crate::fakes::MemRepo>,
    reads: std::sync::atomic::AtomicU32,
    flips_after: u32,
    /// A different version on every read after the flip, not just a new one.
    keeps_changing: bool,
}

#[async_trait::async_trait]
impl domain::MissionRepository for ChangingMission {
    async fn insert_draft(
        &self,
        topic_id: TopicId,
        content: &MissionContent,
        at: time::OffsetDateTime,
        topic_change: Option<domain::StateChange>,
    ) -> Result<Mission, domain::RepositoryError> {
        self.repo
            .insert_draft(topic_id, content, at, topic_change)
            .await
    }

    async fn current(&self, topic_id: TopicId) -> Result<Option<Mission>, domain::RepositoryError> {
        let read = self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut mission = self.repo.current(topic_id).await?;
        if read >= self.flips_after
            && let Some(m) = &mut mission
        {
            m.version += if self.keeps_changing {
                read - self.flips_after + 1
            } else {
                1
            };
            m.content = MissionContent::parse(
                "Voglio pubblicare una libreria",
                "Programmo in Kotlin",
                &["Pubblico un crate".to_owned()],
                &[],
                &[],
            )
            .unwrap();
        }
        Ok(mission)
    }

    async fn open_draft(
        &self,
        topic_id: TopicId,
    ) -> Result<Option<Mission>, domain::RepositoryError> {
        self.repo.open_draft(topic_id).await
    }

    async fn confirm(
        &self,
        mission: &Mission,
        superseded_at: time::OffsetDateTime,
        topic_change: Option<domain::StateChange>,
        follow_up: Option<&Job>,
    ) -> Result<(), domain::RepositoryError> {
        self.repo
            .confirm(mission, superseded_at, topic_change, follow_up)
            .await
    }

    async fn list_versions(
        &self,
        topic_id: TopicId,
        after: Option<domain::MissionCursor>,
        limit: u32,
    ) -> Result<Vec<Mission>, domain::RepositoryError> {
        self.repo.list_versions(topic_id, after, limit).await
    }
}

impl Fixture {
    /// The first decomposition of a topic whose mission is read as changed
    /// after `flips_after` reads; returns the prompts sent to the model.
    async fn decompose_with_changing_mission(
        &self,
        flips_after: u32,
        keeps_changing: bool,
    ) -> Vec<String> {
        self.researching();
        self.repo
            .0
            .lock()
            .unwrap()
            .topics
            .iter_mut()
            .find(|t| t.id == self.topic)
            .unwrap()
            .skills_state = domain::SkillsState::Generating;
        self.jobs
            .enqueue(
                domain::UserId::OWNER,
                self.topic,
                JobKind::SkillDecomposition,
            )
            .await
            .unwrap();
        let handler = Arc::new(crate::RunSkillDecomposition::new(
            self.repo.clone(),
            Arc::new(ChangingMission {
                repo: self.repo.clone(),
                reads: std::sync::atomic::AtomicU32::new(0),
                flips_after,
                keeps_changing,
            }),
            self.repo.clone(),
            self.repo.clone(),
            self.events.clone(),
            crate::SkillDecomposer::new(self.llm.clone(), crate::prompts::skill_prompts()),
            self.clock.clone(),
        ));
        let runner = self.runner_for(vec![(JobKind::SkillDecomposition, handler)]);
        assert!(runner.run_next().await.unwrap());
        self.llm
            .requests
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.system[1].text.clone())
            .collect()
    }
}

#[tokio::test]
async fn a_mission_confirmed_while_the_job_runs_is_decomposed_again() {
    // Read 0 starts the run, read 1 (before saving) sees the new version, read
    // 2 (after the second round) sees the same new version: two rounds.
    let f = fixture(vec![
        text(skills_output("Predict outcome 0")),
        text(skills_output("Predict outcome 0")),
    ])
    .await;
    let prompts = f.decompose_with_changing_mission(1, false).await;

    assert_eq!(prompts.len(), 2);
    assert!(prompts[0].contains("Voglio leggere codice axum"));
    assert!(prompts[1].contains("Voglio pubblicare una libreria"));
    assert_eq!(
        f.jobs_of(JobKind::SkillDecomposition)[0].status,
        JobStatus::Succeeded
    );
    assert_eq!(f.skills_state(), domain::SkillsState::Proposed);
    assert_eq!(f.stored_skill_count(), 6);
    assert_eq!(f.built_from(), Some(3));
}

#[tokio::test]
async fn a_mission_changed_after_the_last_reread_is_decomposed_again_after_the_save() {
    // Window 1: reads 0 and 1 (start, re-read) see version 2; the change lands
    // before the save, so the post-save read (2) sees version 3 and the job
    // runs a second round on it, saved as map version 2 built from mission 3.
    let f = fixture(vec![
        text(skills_output("Predict outcome 0")),
        text(skills_output("Predict outcome 0")),
    ])
    .await;
    let prompts = f.decompose_with_changing_mission(2, false).await;

    assert_eq!(prompts.len(), 2);
    assert!(prompts[0].contains("Voglio leggere codice axum"));
    assert!(prompts[1].contains("Voglio pubblicare una libreria"));
    assert_eq!(
        f.jobs_of(JobKind::SkillDecomposition)[0].status,
        JobStatus::Succeeded
    );
    let t = f.topic_row();
    assert_eq!(t.skills_state, domain::SkillsState::Proposed);
    assert_eq!(t.skills_version, Some(2));
    assert_eq!(f.built_from(), Some(3));
    assert_eq!(f.jobs_of(JobKind::SkillDecomposition).len(), 1);
}

#[tokio::test]
async fn a_mission_confirmed_after_the_save_before_the_job_ends_is_not_lost() {
    // Window 2: the confirmation lands right after the save, while the job is
    // still active. Its enqueue conflicts and must not put the map back: the
    // job's post-save read finds the newer mission and redoes it in place.
    let f = fixture(vec![
        text(skills_output("Predict outcome 0")),
        text(skills_output("Predict outcome 0")),
    ])
    .await;
    f.with_mission_draft().await;
    f.start_generating_job().await;
    let missions = Arc::new(HookedMission {
        repo: f.repo.clone(),
        reads: std::sync::atomic::AtomicU32::new(0),
        fail_at: None,
        confirm_at: Some(2),
        confirmer: Some(Arc::new(f.missions_with(f.jobs.clone()))),
        confirm_map_and_bump_at: None,
        topic: f.topic,
    });
    f.run_skill_job(missions).await;

    assert_eq!(f.requests().len(), 2);
    let jobs = f.jobs_of(JobKind::SkillDecomposition);
    assert_eq!(jobs.len(), 1, "no second job while the first is active");
    assert_eq!(jobs[0].status, JobStatus::Succeeded);
    let t = f.topic_row();
    assert_eq!(t.skills_state, domain::SkillsState::Proposed);
    assert_eq!(t.skills_version, Some(2));
    assert_eq!(f.built_from(), Some(3));
}

#[tokio::test]
async fn a_map_confirmed_just_after_the_save_is_reopened_for_a_newer_mission() {
    // The learner confirms the saved map and a newer mission lands before the
    // post-save read: the state to reopen is `confirmed`, not `proposed`.
    let f = fixture(vec![
        text(skills_output("Predict outcome 0")),
        text(skills_output("Predict outcome 0")),
    ])
    .await;
    f.researching();
    f.start_generating_job().await;
    let missions = Arc::new(HookedMission {
        repo: f.repo.clone(),
        reads: std::sync::atomic::AtomicU32::new(0),
        fail_at: None,
        confirm_at: None,
        confirmer: None,
        confirm_map_and_bump_at: Some(2),
        topic: f.topic,
    });
    f.run_skill_job(missions).await;

    assert_eq!(f.requests().len(), 2);
    assert!(f.events.snapshot().iter().any(|e| matches!(
        &e.payload,
        TopicEventPayload::TopicUpdated(t) if t.skills_state == domain::SkillsState::Generating
    )));
    let t = f.topic_row();
    assert_eq!(t.skills_state, domain::SkillsState::Proposed);
    assert_eq!(t.skills_version, Some(2));
    assert_eq!(f.built_from(), Some(3));
}

#[tokio::test]
async fn a_spent_redo_budget_after_the_save_leaves_a_stamp_the_next_read_catches_up() {
    // The mission changes on every read: the job spends its budget, saves a
    // map stamped with an old version and ends. A later read sees the newer
    // confirmed mission and queues a new job.
    let f = fixture(vec![
        text(skills_output("Predict outcome 0")),
        text(skills_output("Predict outcome 0")),
        text(skills_output("Predict outcome 0")),
    ])
    .await;
    f.decompose_with_changing_mission(0, true).await;
    assert_eq!(f.built_from(), Some(5));
    assert_eq!(f.skills_state(), domain::SkillsState::Proposed);
    f.set_current_mission_version(6);
    let (service, _) = f.catch_up_services();

    service.map(domain::UserId::OWNER, f.topic).await.unwrap();

    assert_eq!(f.skills_state(), domain::SkillsState::Generating);
    let jobs = f.jobs_of(JobKind::SkillDecomposition);
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[0].status, JobStatus::Succeeded);
    assert_eq!(jobs[1].status, JobStatus::Queued);
}

#[tokio::test]
async fn next_step_catches_up_a_socratic_topic_but_not_a_standard_one() {
    for (mode, queued) in [
        (domain::TopicMode::Socratic, 1),
        (domain::TopicMode::Standard, 0),
    ] {
        let f = fixture(vec![]).await;
        f.stale_map(domain::SkillsState::Confirmed);
        f.repo
            .0
            .lock()
            .unwrap()
            .topics
            .iter_mut()
            .find(|t| t.id == f.topic)
            .unwrap()
            .tutoring_mode = mode;
        let (_, catch_up) = f.catch_up_services();
        let service = crate::NextStepService::new(
            f.repo.clone(),
            f.repo.clone(),
            Arc::new(crate::review_tests::FakeReviews::default()),
            f.repo.clone(),
            f.repo.clone(),
            f.clock.clone(),
        )
        .with_catch_up(catch_up);

        let _ = service.next(domain::UserId::OWNER, f.topic).await;

        assert_eq!(
            f.jobs_of(JobKind::SkillDecomposition).len(),
            queued,
            "{mode:?}"
        );
    }
}

#[tokio::test]
async fn a_mission_read_error_in_the_reread_loop_saves_the_map_it_has() {
    // Read 1 (the re-read) fails: the round's map is saved, stamped with the
    // mission it used; the post-save read (2) works and sees nothing newer.
    let f = fixture(vec![text(skills_output("Predict outcome 0"))]).await;
    f.researching();
    f.start_generating_job().await;
    let missions = Arc::new(HookedMission {
        repo: f.repo.clone(),
        reads: std::sync::atomic::AtomicU32::new(0),
        fail_at: Some(1),
        confirm_at: None,
        confirmer: None,
        confirm_map_and_bump_at: None,
        topic: f.topic,
    });
    f.run_skill_job(missions).await;

    assert_eq!(f.requests().len(), 1);
    assert_eq!(
        f.jobs_of(JobKind::SkillDecomposition)[0].status,
        JobStatus::Succeeded
    );
    assert_eq!(f.skills_state(), domain::SkillsState::Proposed);
    assert_eq!(f.stored_skill_count(), 6);
    assert_eq!(f.built_from(), Some(2));
}

#[tokio::test]
async fn a_mission_read_error_after_the_save_keeps_the_saved_map() {
    let f = fixture(vec![text(skills_output("Predict outcome 0"))]).await;
    f.researching();
    f.start_generating_job().await;
    let missions = Arc::new(HookedMission {
        repo: f.repo.clone(),
        reads: std::sync::atomic::AtomicU32::new(0),
        fail_at: Some(2),
        confirm_at: None,
        confirmer: None,
        confirm_map_and_bump_at: None,
        topic: f.topic,
    });
    f.run_skill_job(missions).await;

    assert_eq!(
        f.jobs_of(JobKind::SkillDecomposition)[0].status,
        JobStatus::Succeeded
    );
    assert_eq!(f.skills_state(), domain::SkillsState::Proposed);
    assert_eq!(f.built_from(), Some(2));
}

impl Fixture {
    /// The mission of the topic becomes version `version` (confirmed), as if a
    /// confirmation had landed without going through the mission service.
    fn set_current_mission_version(&self, version: u32) {
        let mut s = self.repo.0.lock().unwrap();
        let topic = self.topic;
        s.missions
            .iter_mut()
            .filter(|m| m.topic_id == topic)
            .max_by_key(|m| m.version)
            .unwrap()
            .version = version;
    }

    fn built_from(&self) -> Option<u32> {
        let s = self.repo.0.lock().unwrap();
        s.skill_mission_versions
            .iter()
            .find(|(t, _)| *t == self.topic)
            .map(|(_, v)| *v)
    }

    /// The topic is `generating` with its decomposition job queued.
    async fn start_generating_job(&self) {
        self.repo
            .0
            .lock()
            .unwrap()
            .topics
            .iter_mut()
            .find(|t| t.id == self.topic)
            .unwrap()
            .skills_state = domain::SkillsState::Generating;
        self.jobs
            .enqueue(
                domain::UserId::OWNER,
                self.topic,
                JobKind::SkillDecomposition,
            )
            .await
            .unwrap();
    }

    /// Runs the queued decomposition job through the runner (the job stays
    /// active while its handler runs, as in production).
    async fn run_skill_job(&self, missions: Arc<dyn domain::MissionRepository>) {
        let handler = Arc::new(crate::RunSkillDecomposition::new(
            self.repo.clone(),
            missions,
            self.repo.clone(),
            self.repo.clone(),
            self.events.clone(),
            crate::SkillDecomposer::new(self.llm.clone(), crate::prompts::skill_prompts()),
            self.clock.clone(),
        ));
        let runner = self.runner_for(vec![(JobKind::SkillDecomposition, handler)]);
        assert!(runner.run_next().await.unwrap());
    }

    fn catch_up_services(&self) -> (crate::SkillService, Arc<crate::DecompositionCatchUp>) {
        let catch_up = Arc::new(crate::DecompositionCatchUp::new(
            self.jobs.clone(),
            self.repo.clone(),
            self.repo.clone(),
            self.repo.clone(),
            self.events.clone(),
            self.clock.clone(),
        ));
        let service = crate::SkillService::new(
            self.repo.clone(),
            self.repo.clone(),
            self.events.clone(),
            self.clock.clone(),
        )
        .with_jobs(self.jobs.clone())
        .with_catch_up(catch_up.clone());
        (service, catch_up)
    }

    /// A map built from mission 1 while the confirmed one is version 2.
    fn stale_map(&self, state: domain::SkillsState) {
        self.researching();
        self.seed_version_one(state);
        self.repo
            .0
            .lock()
            .unwrap()
            .skill_mission_versions
            .push((self.topic, 1));
    }
}

/// A mission repository that fails, or confirms a newer mission, on a given
/// read (counted from 0), to hit the windows of the decomposition job.
struct HookedMission {
    repo: Arc<crate::fakes::MemRepo>,
    reads: std::sync::atomic::AtomicU32,
    fail_at: Option<u32>,
    confirm_at: Option<u32>,
    confirmer: Option<Arc<crate::MissionService>>,
    /// On this read the map is confirmed by the learner and the mission moves
    /// to version 3 with no job queued (a change that never reached
    /// `start_after_mission_change`).
    confirm_map_and_bump_at: Option<u32>,
    topic: TopicId,
}

#[async_trait::async_trait]
impl domain::MissionRepository for HookedMission {
    async fn insert_draft(
        &self,
        topic_id: TopicId,
        content: &MissionContent,
        at: time::OffsetDateTime,
        topic_change: Option<domain::StateChange>,
    ) -> Result<Mission, domain::RepositoryError> {
        self.repo
            .insert_draft(topic_id, content, at, topic_change)
            .await
    }

    async fn current(&self, topic_id: TopicId) -> Result<Option<Mission>, domain::RepositoryError> {
        let read = self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if self.fail_at == Some(read) {
            return Err(domain::RepositoryError::Storage("read failed".into()));
        }
        if self.confirm_map_and_bump_at == Some(read) {
            let mut s = self.repo.0.lock().unwrap();
            let topic = self.topic;
            s.topics
                .iter_mut()
                .find(|t| t.id == topic)
                .unwrap()
                .skills_state = domain::SkillsState::Confirmed;
            s.missions
                .iter_mut()
                .filter(|m| m.topic_id == topic)
                .max_by_key(|m| m.version)
                .unwrap()
                .version = 3;
        }
        if self.confirm_at == Some(read)
            && let Some(service) = &self.confirmer
        {
            service
                .confirm(domain::UserId::OWNER, self.topic, Some(3))
                .await
                .unwrap();
        }
        self.repo.current(topic_id).await
    }

    async fn open_draft(
        &self,
        topic_id: TopicId,
    ) -> Result<Option<Mission>, domain::RepositoryError> {
        self.repo.open_draft(topic_id).await
    }

    async fn confirm(
        &self,
        mission: &Mission,
        superseded_at: time::OffsetDateTime,
        topic_change: Option<domain::StateChange>,
        follow_up: Option<&Job>,
    ) -> Result<(), domain::RepositoryError> {
        self.repo
            .confirm(mission, superseded_at, topic_change, follow_up)
            .await
    }

    async fn list_versions(
        &self,
        topic_id: TopicId,
        after: Option<domain::MissionCursor>,
        limit: u32,
    ) -> Result<Vec<Mission>, domain::RepositoryError> {
        self.repo.list_versions(topic_id, after, limit).await
    }
}

#[tokio::test]
async fn reading_a_map_older_than_the_mission_queues_one_decomposition() {
    for from in [
        domain::SkillsState::Proposed,
        domain::SkillsState::Confirmed,
    ] {
        let f = fixture(vec![]).await;
        f.stale_map(from);
        let (service, _) = f.catch_up_services();

        let first = service.map(domain::UserId::OWNER, f.topic).await.unwrap();
        let second = service.map(domain::UserId::OWNER, f.topic).await.unwrap();

        assert_eq!(f.jobs_of(JobKind::SkillDecomposition).len(), 1);
        assert_eq!(f.skills_state(), domain::SkillsState::Generating);
        assert_eq!(first.status, second.status);
        assert_eq!(first.status, crate::skills::MapStatus::Generating);
    }
}

#[tokio::test]
async fn reading_a_map_built_from_the_current_mission_queues_nothing() {
    let f = fixture(vec![]).await;
    f.stale_map(domain::SkillsState::Proposed);
    f.repo.0.lock().unwrap().skill_mission_versions[0].1 = 2;
    let (service, _) = f.catch_up_services();

    service.map(domain::UserId::OWNER, f.topic).await.unwrap();

    assert_eq!(f.jobs_of(JobKind::SkillDecomposition).len(), 0);
    assert_eq!(f.skills_state(), domain::SkillsState::Proposed);
}

#[tokio::test]
async fn reading_a_map_with_no_stamp_queues_nothing() {
    let f = fixture(vec![]).await;
    f.researching();
    f.seed_version_one(domain::SkillsState::Confirmed);
    let (service, _) = f.catch_up_services();

    service.map(domain::UserId::OWNER, f.topic).await.unwrap();

    assert_eq!(f.jobs_of(JobKind::SkillDecomposition).len(), 0);
}

#[tokio::test]
async fn a_generating_map_is_caught_up_only_when_its_last_job_succeeded() {
    // An orphan (a change raced the end of a job that succeeded) is queued; a
    // running job reads the mission itself; a failed one waits for the retry.
    for (status, queued) in [
        (JobStatus::Succeeded, 1),
        (JobStatus::Running, 0),
        (JobStatus::Failed, 0),
    ] {
        let f = fixture(vec![]).await;
        f.stale_map(domain::SkillsState::Generating);
        f.jobs
            .enqueue(domain::UserId::OWNER, f.topic, JobKind::SkillDecomposition)
            .await
            .unwrap();
        {
            let mut s = f.repo.0.lock().unwrap();
            s.jobs
                .iter_mut()
                .find(|j| j.kind == JobKind::SkillDecomposition)
                .unwrap()
                .status = status;
        }
        let (service, _) = f.catch_up_services();

        service.map(domain::UserId::OWNER, f.topic).await.unwrap();

        let total = f.jobs_of(JobKind::SkillDecomposition).len();
        // A succeeded job is no longer active, so the new one is the second.
        assert_eq!(total, 1 + queued, "{status:?}");
        assert_eq!(f.skills_state(), domain::SkillsState::Generating);
    }
}

#[tokio::test]
async fn a_read_without_a_model_key_changes_nothing() {
    let f = fixture(vec![]).await;
    f.stale_map(domain::SkillsState::Proposed);
    let catch_up = Arc::new(crate::DecompositionCatchUp::new(
        f.keyless_jobs(),
        f.repo.clone(),
        f.repo.clone(),
        f.repo.clone(),
        f.events.clone(),
        f.clock.clone(),
    ));
    let service = crate::SkillService::new(
        f.repo.clone(),
        f.repo.clone(),
        f.events.clone(),
        f.clock.clone(),
    )
    .with_catch_up(catch_up);

    service.map(domain::UserId::OWNER, f.topic).await.unwrap();

    assert_eq!(f.skills_state(), domain::SkillsState::Proposed);
    assert_eq!(f.jobs_of(JobKind::SkillDecomposition).len(), 0);
}

#[tokio::test]
async fn a_mission_that_keeps_changing_stops_after_two_extra_rounds() {
    // A different version on every read: one round plus two extra, then it saves.
    let f = fixture(vec![
        text(skills_output("Predict outcome 0")),
        text(skills_output("Predict outcome 0")),
        text(skills_output("Predict outcome 0")),
    ])
    .await;
    let prompts = f.decompose_with_changing_mission(0, true).await;

    assert_eq!(prompts.len(), 3);
    assert_eq!(
        f.jobs_of(JobKind::SkillDecomposition)[0].status,
        JobStatus::Succeeded
    );
    assert_eq!(f.skills_state(), domain::SkillsState::Proposed);
    // The map saved is the last round's, built from the mission it used
    // (version 5 here), not from the newer one read after it: the stamp stays
    // behind so the catch-up on the next read redoes it.
    assert_eq!(f.stored_skill_count(), 6);
    assert_eq!(f.topic_row().skills_version, Some(1));
    assert_eq!(f.built_from(), Some(5));
}

#[tokio::test]
async fn the_new_version_keeps_levels_retires_what_was_dropped_and_adds_what_is_new() {
    use domain::SkillStatus::{Active, Retired};
    let f = fixture(vec![text(changed_skills_output())]).await;
    f.with_mission_draft().await;
    f.seed_version_one(domain::SkillsState::Confirmed);
    f.confirm_draft(f.jobs.clone()).await;
    let runner = f.runner_for(vec![(JobKind::SkillDecomposition, f.skills_handler())]);
    assert!(runner.run_next().await.unwrap());

    let job = f.jobs_of(JobKind::SkillDecomposition).remove(0);
    assert_eq!(job.status, JobStatus::Succeeded);
    let t = f.topic_row();
    assert_eq!(t.skills_state, domain::SkillsState::Proposed);
    assert_eq!(t.skills_version, Some(2));
    assert_eq!(
        t.skills_proposed_at,
        Some(domain::Clock::now(f.clock.as_ref()))
    );
    assert_eq!(t.skills_confirmed_at, None);

    let mut got = skill_keys(&f);
    got.sort_by(|a, b| a.0.cmp(&b.0));
    let expected = [
        ("k0", Retired, 0),
        ("k1", Active, 3), // kept, level and renamed
        ("k2", Active, 0),
        ("k3", Active, 0),
        ("k4", Active, 0),
        ("k5", Retired, 2), // dropped, level kept
        ("n1", Active, 0),  // new
    ]
    .map(|(k, s, l)| (k.to_owned(), s, l));
    assert_eq!(got, expected);
    let kept_name = {
        let s = f.repo.0.lock().unwrap();
        s.skill_trees[0]
            .1
            .iter()
            .flat_map(|b| &b.skills)
            .find(|k| k.key.as_str() == "k1")
            .unwrap()
            .name
            .clone()
    };
    assert_eq!(kept_name, "Reword the borrow rule");
    assert_eq!(f.skill_event_kinds(), ["skills_proposed"]);
    // The model saw the mission change variant: the current skills, not none.
    let request = f.requests().remove(0);
    let prompt = request
        .system
        .iter()
        .map(|p| p.text.clone())
        .collect::<String>();
    assert!(prompt.contains("[k1] Old skill 1"), "{prompt}");
}

#[tokio::test]
async fn a_save_for_a_map_that_is_not_generating_writes_nothing() {
    let f = fixture(vec![]).await;
    f.researching();
    f.seed_version_one(domain::SkillsState::Confirmed);
    let before = (skill_keys(&f), f.topic_row());
    let title = domain::TopicTitle::parse("Rust").unwrap();
    let drafts = (0..4)
        .map(|i| domain::SkillDraft {
            key: format!("z{i}"),
            name: format!("Other {i}"),
            description: "d".into(),
        })
        .collect();
    let tree = domain::SkillTree::flat(&title, drafts).unwrap();
    let applied = domain::SkillRepository::save_version(
        f.repo.as_ref(),
        domain::UserId::OWNER,
        f.topic,
        tree.branches(),
        2,
        3,
        datetime!(2026-11-11 10:00:00 UTC),
    )
    .await
    .unwrap();

    assert!(!applied);
    assert_eq!((skill_keys(&f), f.topic_row()), before);
}

// --- The once-only skill_backfill trigger of the two GETs ---

impl Fixture {
    /// An existing topic: research done, no map, no job ever created.
    fn ready_without_map(&self) {
        let mut s = self.repo.0.lock().unwrap();
        s.topics
            .iter_mut()
            .find(|t| t.id == self.topic)
            .unwrap()
            .state = TopicState::Ready;
    }

    fn next_step_service(
        &self,
        catch_up: Arc<crate::DecompositionCatchUp>,
    ) -> crate::NextStepService {
        crate::NextStepService::new(
            self.repo.clone(),
            self.repo.clone(),
            Arc::new(crate::review_tests::FakeReviews::default()),
            self.repo.clone(),
            self.repo.clone(),
            self.clock.clone(),
        )
        .with_catch_up(catch_up)
    }

    fn set_job_status(&self, kind: JobKind, status: JobStatus) {
        let mut s = self.repo.0.lock().unwrap();
        s.jobs.iter_mut().find(|j| j.kind == kind).unwrap().status = status;
    }
}

#[tokio::test]
async fn reading_the_map_of_a_ready_topic_starts_the_backfill_once() {
    let f = fixture(vec![]).await;
    f.ready_without_map();
    let (service, _) = f.catch_up_services();

    let first = service.map(domain::UserId::OWNER, f.topic).await.unwrap();
    let second = service.map(domain::UserId::OWNER, f.topic).await.unwrap();

    let jobs = f.jobs_of(JobKind::SkillBackfill);
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].status, JobStatus::Queued);
    assert_eq!(f.skills_state(), domain::SkillsState::Generating);
    assert_eq!(first.job_id, Some(jobs[0].id));
    assert_eq!(second.job_id, Some(jobs[0].id));
    assert_eq!(f.jobs_of(JobKind::SkillDecomposition).len(), 0);
}

#[tokio::test]
async fn reading_the_next_step_starts_the_backfill_in_any_mode() {
    for mode in [domain::TopicMode::Socratic, domain::TopicMode::Standard] {
        let f = fixture(vec![]).await;
        f.ready_without_map();
        f.set_mode(mode);
        let (_, catch_up) = f.catch_up_services();
        let service = f.next_step_service(catch_up);

        let step = service.next(domain::UserId::OWNER, f.topic).await.unwrap();
        service.next(domain::UserId::OWNER, f.topic).await.unwrap();

        let jobs = f.jobs_of(JobKind::SkillBackfill);
        assert_eq!(jobs.len(), 1, "{mode:?}");
        assert_eq!(
            f.skills_state(),
            domain::SkillsState::Generating,
            "{mode:?}"
        );
        if mode == domain::TopicMode::Socratic {
            assert_eq!(step.job_id, Some(jobs[0].id));
        }
    }
}

#[tokio::test]
async fn concurrent_reads_create_one_backfill_job() {
    let f = fixture(vec![]).await;
    f.ready_without_map();
    let (service, _) = f.catch_up_services();

    let (a, b, c) = tokio::join!(
        service.map(domain::UserId::OWNER, f.topic),
        service.map(domain::UserId::OWNER, f.topic),
        service.map(domain::UserId::OWNER, f.topic),
    );
    a.unwrap();
    b.unwrap();
    c.unwrap();

    assert_eq!(f.jobs_of(JobKind::SkillBackfill).len(), 1);
}

#[tokio::test]
async fn a_failed_backfill_is_not_restarted_by_a_read() {
    let f = fixture(vec![]).await;
    f.ready_without_map();
    let (service, _) = f.catch_up_services();
    service.map(domain::UserId::OWNER, f.topic).await.unwrap();
    f.set_job_status(JobKind::SkillBackfill, JobStatus::Failed);

    let view = service.map(domain::UserId::OWNER, f.topic).await.unwrap();
    // Also with the state put back to none by hand: a job ever created counts.
    f.repo
        .0
        .lock()
        .unwrap()
        .topics
        .iter_mut()
        .find(|t| t.id == f.topic)
        .unwrap()
        .skills_state = domain::SkillsState::None;
    let again = service.map(domain::UserId::OWNER, f.topic).await.unwrap();

    let jobs = f.jobs_of(JobKind::SkillBackfill);
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].status, JobStatus::Failed);
    assert_eq!(view.job_id, Some(jobs[0].id));
    assert_eq!(again.job_id, Some(jobs[0].id));
}

#[tokio::test]
async fn a_topic_not_ready_or_with_a_map_starts_no_backfill() {
    // Research running.
    let f = fixture(vec![]).await;
    f.researching();
    let (service, _) = f.catch_up_services();
    service.map(domain::UserId::OWNER, f.topic).await.unwrap();
    assert_eq!(f.jobs_of(JobKind::SkillBackfill).len(), 0);
    assert_eq!(f.skills_state(), domain::SkillsState::None);

    // Ready with a map, in every state that has one.
    for state in [
        domain::SkillsState::Proposed,
        domain::SkillsState::Confirmed,
    ] {
        let f = fixture(vec![]).await;
        f.ready_without_map();
        f.seed_version_one(state);
        let (service, _) = f.catch_up_services();
        service.map(domain::UserId::OWNER, f.topic).await.unwrap();
        assert_eq!(f.jobs_of(JobKind::SkillBackfill).len(), 0, "{state:?}");
        assert_eq!(f.skills_state(), state);
    }
}

#[tokio::test]
async fn without_a_key_the_backfill_writes_nothing_until_a_key_is_added() {
    let f = fixture(vec![]).await;
    f.ready_without_map();
    let users = crate::fakes::MemUsers::with_owner();
    let cipher = Arc::new(crate::fakes::FakeCipher);
    let jobs = Arc::new(crate::JobService::new(
        f.repo.clone(),
        f.repo.clone(),
        f.events.clone(),
        f.clock.clone(),
        Arc::new(crate::fakes::SeqIds::default()),
        Arc::new(crate::LlmKeys::new(users.clone(), cipher.clone())),
    ));
    let catch_up = Arc::new(crate::DecompositionCatchUp::new(
        jobs.clone(),
        f.repo.clone(),
        f.repo.clone(),
        f.repo.clone(),
        f.events.clone(),
        f.clock.clone(),
    ));
    let service = crate::SkillService::new(
        f.repo.clone(),
        f.repo.clone(),
        f.events.clone(),
        f.clock.clone(),
    )
    .with_jobs(jobs)
    .with_catch_up(catch_up);

    let view = service.map(domain::UserId::OWNER, f.topic).await.unwrap();
    assert_eq!(f.jobs_of(JobKind::SkillBackfill).len(), 0);
    assert_eq!(f.skills_state(), domain::SkillsState::None);
    assert_eq!(view.job_id, None);

    users.give_key(domain::UserId::OWNER, &cipher, "sk-owner");
    let view = service.map(domain::UserId::OWNER, f.topic).await.unwrap();

    let jobs = f.jobs_of(JobKind::SkillBackfill);
    assert_eq!(jobs.len(), 1);
    assert_eq!(f.skills_state(), domain::SkillsState::Generating);
    assert_eq!(view.job_id, Some(jobs[0].id));
}

// --- Recovery of a topic left `generating` with no skill job ---

/// The two reads that run the catch-up.
#[derive(Debug, Clone, Copy)]
enum MapRead {
    Map,
    NextStep,
}

const MAP_READS: [MapRead; 2] = [MapRead::Map, MapRead::NextStep];

impl Fixture {
    /// A ready socratic topic (the mode whose next step reports the job) left
    /// `generating` by a start that never stored its job.
    fn stuck(&self) {
        self.ready_without_map();
        self.set_mode(domain::TopicMode::Socratic);
        self.repo
            .0
            .lock()
            .unwrap()
            .topics
            .iter_mut()
            .find(|t| t.id == self.topic)
            .unwrap()
            .skills_state = domain::SkillsState::Generating;
    }

    /// One read of `which`; the job id its response reports.
    async fn read_job_id(
        &self,
        which: MapRead,
        catch_up: &Arc<crate::DecompositionCatchUp>,
    ) -> Option<domain::JobId> {
        match which {
            MapRead::Map => {
                crate::SkillService::new(
                    self.repo.clone(),
                    self.repo.clone(),
                    self.events.clone(),
                    self.clock.clone(),
                )
                .with_jobs(self.jobs.clone())
                .with_catch_up(catch_up.clone())
                .map(domain::UserId::OWNER, self.topic)
                .await
                .unwrap()
                .job_id
            }
            MapRead::NextStep => {
                self.next_step_service(catch_up.clone())
                    .next(domain::UserId::OWNER, self.topic)
                    .await
                    .unwrap()
                    .job_id
            }
        }
    }

    fn skill_jobs(&self) -> usize {
        self.jobs_of(JobKind::SkillBackfill).len() + self.jobs_of(JobKind::SkillDecomposition).len()
    }
}

#[tokio::test]
async fn reading_a_stuck_topic_queues_one_job_and_reports_it() {
    for which in MAP_READS {
        let f = fixture(vec![]).await;
        f.stuck();
        let (_, catch_up) = f.catch_up_services();

        let first = f.read_job_id(which, &catch_up).await;
        let second = f.read_job_id(which, &catch_up).await;

        let jobs = f.jobs_of(JobKind::SkillBackfill);
        assert_eq!(f.skill_jobs(), 1, "{which:?}");
        assert_eq!(jobs[0].status, JobStatus::Queued, "{which:?}");
        assert_eq!(first, Some(jobs[0].id), "{which:?}");
        assert_eq!(second, Some(jobs[0].id), "{which:?}");
        assert_eq!(f.skills_state(), domain::SkillsState::Generating);
        // The state did not move: only the job is news.
        assert!(
            !f.events
                .snapshot()
                .iter()
                .any(|e| matches!(e.payload, TopicEventPayload::TopicUpdated(_))),
            "{which:?}"
        );
    }
}

#[tokio::test]
async fn concurrent_reads_of_a_stuck_topic_store_one_job() {
    for which in MAP_READS {
        let f = fixture(vec![]).await;
        f.stuck();
        let (_, catch_up) = f.catch_up_services();
        // All three read "no skill job" before any of them writes.
        f.repo.0.lock().unwrap().skill_lookup_gate = Some(crate::fakes::LookupGate::new(3, 3));

        let (a, b, c) = tokio::join!(
            f.read_job_id(which, &catch_up),
            f.read_job_id(which, &catch_up),
            f.read_job_id(which, &catch_up),
        );

        // The one-active-job rule alone also gives this: the guard is pinned
        // by the stale lookup below.
        let jobs = f.jobs_of(JobKind::SkillBackfill);
        assert_eq!(f.skill_jobs(), 1, "{which:?}");
        assert_eq!([a, b, c], [Some(jobs[0].id); 3], "{which:?}");
    }
}

#[tokio::test]
async fn a_read_with_a_stale_lookup_does_not_restart_a_job_that_failed_meanwhile() {
    for which in MAP_READS {
        let f = fixture(vec![]).await;
        f.stuck();
        let (_, catch_up) = f.catch_up_services();
        let gate = crate::fakes::LookupGate::new(1, 2);
        f.repo.0.lock().unwrap().skill_lookup_gate = Some(gate.clone());

        // The first read is held after seeing no job; the second one starts
        // the job, which fails before the first goes on.
        tokio::join!(f.read_job_id(which, &catch_up), async {
            f.read_job_id(which, &catch_up).await;
            f.set_job_status(JobKind::SkillBackfill, JobStatus::Failed);
            gate.release.wait().await;
        });

        assert_eq!(f.skill_jobs(), 1, "{which:?}");
    }
}

#[tokio::test]
async fn an_active_research_blocks_the_recovery_of_a_stuck_topic() {
    for which in MAP_READS {
        for status in [JobStatus::Queued, JobStatus::Running] {
            let f = fixture(vec![]).await;
            f.stuck();
            f.jobs
                .enqueue(domain::UserId::OWNER, f.topic, JobKind::Research)
                .await
                .unwrap();
            f.set_job_status(JobKind::Research, status);
            let (_, catch_up) = f.catch_up_services();

            let job_id = f.read_job_id(which, &catch_up).await;

            assert_eq!(f.skill_jobs(), 0, "{which:?} {status:?}");
            assert_eq!(job_id, None, "{which:?} {status:?}");
        }
    }
}

#[tokio::test]
async fn a_stuck_topic_without_a_key_is_recovered_by_the_first_read_after_one_is_added() {
    for which in MAP_READS {
        let f = fixture(vec![]).await;
        f.stuck();
        let users = crate::fakes::MemUsers::with_owner();
        let cipher = Arc::new(crate::fakes::FakeCipher);
        let jobs = Arc::new(crate::JobService::new(
            f.repo.clone(),
            f.repo.clone(),
            f.events.clone(),
            f.clock.clone(),
            Arc::new(crate::fakes::SeqIds::default()),
            Arc::new(crate::LlmKeys::new(users.clone(), cipher.clone())),
        ));
        let catch_up = Arc::new(crate::DecompositionCatchUp::new(
            jobs,
            f.repo.clone(),
            f.repo.clone(),
            f.repo.clone(),
            f.events.clone(),
            f.clock.clone(),
        ));
        let before = f.topic_row();

        let job_id = f.read_job_id(which, &catch_up).await;

        assert_eq!(job_id, None, "{which:?}");
        assert_eq!(f.skill_jobs(), 0, "{which:?}");
        assert_eq!(f.topic_row(), before, "{which:?}");
        assert!(f.events.snapshot().is_empty(), "{which:?}");

        users.give_key(domain::UserId::OWNER, &cipher, "sk-owner");
        let job_id = f.read_job_id(which, &catch_up).await;

        let jobs = f.jobs_of(JobKind::SkillBackfill);
        assert_eq!(f.skill_jobs(), 1, "{which:?}");
        assert_eq!(job_id, Some(jobs[0].id), "{which:?}");
    }
}

#[tokio::test]
async fn a_read_of_a_stuck_topic_writes_nothing_when_the_daily_budget_is_spent() {
    for which in MAP_READS {
        let f = fixture(vec![]).await;
        f.stuck();
        let users = crate::fakes::MemUsers::with_owner();
        let cipher = Arc::new(crate::fakes::FakeCipher);
        users.give_key(domain::UserId::OWNER, &cipher, "sk-owner");
        let budget =
            crate::LlmBudget::new(Arc::new(crate::calls_tests::Spent), f.clock.clone(), 10);
        let jobs = Arc::new(crate::JobService::new(
            f.repo.clone(),
            f.repo.clone(),
            f.events.clone(),
            f.clock.clone(),
            Arc::new(crate::fakes::SeqIds::default()),
            Arc::new(crate::LlmKeys::new(users, cipher).with_budget(Arc::new(budget))),
        ));
        let catch_up = Arc::new(crate::DecompositionCatchUp::new(
            jobs,
            f.repo.clone(),
            f.repo.clone(),
            f.repo.clone(),
            f.events.clone(),
            f.clock.clone(),
        ));
        let before = f.topic_row();

        let job_id = f.read_job_id(which, &catch_up).await;

        assert_eq!(job_id, None, "{which:?}");
        assert_eq!(f.skill_jobs(), 0, "{which:?}");
        assert_eq!(f.topic_row(), before, "{which:?}");
        assert!(f.events.snapshot().is_empty(), "{which:?}");
    }
}

#[tokio::test]
async fn a_read_adds_no_job_to_a_generating_topic_that_already_had_one() {
    for which in MAP_READS {
        for kind in [JobKind::SkillBackfill, JobKind::SkillDecomposition] {
            for status in [JobStatus::Queued, JobStatus::Running, JobStatus::Failed] {
                let f = fixture(vec![]).await;
                f.stuck();
                f.jobs
                    .enqueue(domain::UserId::OWNER, f.topic, kind)
                    .await
                    .unwrap();
                f.set_job_status(kind, status);
                let (_, catch_up) = f.catch_up_services();

                let job_id = f.read_job_id(which, &catch_up).await;

                let jobs = f.jobs_of(kind);
                assert_eq!(f.skill_jobs(), 1, "{which:?} {kind:?} {status:?}");
                assert_eq!(jobs[0].status, status, "{which:?} {kind:?}");
                assert_eq!(job_id, Some(jobs[0].id), "{which:?} {kind:?} {status:?}");
            }
        }
    }
}

#[tokio::test]
async fn the_map_job_is_the_newer_of_decomposition_and_backfill() {
    let f = fixture(vec![]).await;
    f.ready_without_map();
    let (service, _) = f.catch_up_services();
    f.jobs
        .enqueue(domain::UserId::OWNER, f.topic, JobKind::SkillDecomposition)
        .await
        .unwrap();
    f.set_job_status(JobKind::SkillDecomposition, JobStatus::Failed);
    f.clock.set(datetime!(2026-11-08 10:05:00 UTC));
    let backfill = f
        .jobs
        .enqueue(domain::UserId::OWNER, f.topic, JobKind::SkillBackfill)
        .await
        .unwrap();
    f.repo
        .0
        .lock()
        .unwrap()
        .topics
        .iter_mut()
        .find(|t| t.id == f.topic)
        .unwrap()
        .skills_state = domain::SkillsState::Generating;

    let view = service.map(domain::UserId::OWNER, f.topic).await.unwrap();

    assert_eq!(view.job_id, Some(backfill.id));
}

#[tokio::test]
async fn the_mission_catch_up_does_not_misfire_on_backfill_states() {
    // A generating map whose latest job is a backfill: queued, running or
    // failed waits; only a succeeded one is an orphan, as for a decomposition.
    for (status, queued) in [
        (JobStatus::Queued, 0),
        (JobStatus::Running, 0),
        (JobStatus::Failed, 0),
        (JobStatus::Succeeded, 1),
    ] {
        let f = fixture(vec![]).await;
        f.stale_map(domain::SkillsState::Generating);
        f.jobs
            .enqueue(domain::UserId::OWNER, f.topic, JobKind::SkillBackfill)
            .await
            .unwrap();
        f.set_job_status(JobKind::SkillBackfill, status);
        let (service, _) = f.catch_up_services();

        service.map(domain::UserId::OWNER, f.topic).await.unwrap();

        assert_eq!(
            f.jobs_of(JobKind::SkillDecomposition).len(),
            queued,
            "{status:?}"
        );
        assert_eq!(f.jobs_of(JobKind::SkillBackfill).len(), 1, "{status:?}");
    }
}

#[tokio::test]
async fn a_backfill_queued_before_the_end_of_the_research_blocks_the_decomposition() {
    let f = fixture(vec![]).await;
    f.ready_without_map();
    let (service, _) = f.catch_up_services();
    service.map(domain::UserId::OWNER, f.topic).await.unwrap();
    assert_eq!(f.jobs_of(JobKind::SkillBackfill).len(), 1);
    let topic = f.repo.0.lock().unwrap().topics[0].clone();

    crate::skill_job::start_after_research(
        &f.jobs,
        f.repo.as_ref(),
        f.events.as_ref(),
        f.clock.as_ref(),
        &topic,
    )
    .await;

    assert_eq!(f.jobs_of(JobKind::SkillDecomposition).len(), 0);
}

#[tokio::test]
async fn a_failed_backfill_does_not_block_the_decomposition_after_research() {
    let f = fixture(vec![]).await;
    f.ready_without_map();
    let (service, _) = f.catch_up_services();
    service.map(domain::UserId::OWNER, f.topic).await.unwrap();
    f.set_job_status(JobKind::SkillBackfill, JobStatus::Failed);
    // The failed job left the state generating; research starts from none.
    let topic = {
        let mut s = f.repo.0.lock().unwrap();
        s.topics[0].skills_state = domain::SkillsState::None;
        s.topics[0].clone()
    };

    crate::skill_job::start_after_research(
        &f.jobs,
        f.repo.as_ref(),
        f.events.as_ref(),
        f.clock.as_ref(),
        &topic,
    )
    .await;

    assert_eq!(f.jobs_of(JobKind::SkillDecomposition).len(), 1);
}

#[tokio::test]
async fn a_decomposition_or_a_running_research_blocks_the_backfill() {
    for kind in [JobKind::SkillDecomposition, JobKind::Research] {
        let f = fixture(vec![]).await;
        f.ready_without_map();
        f.jobs
            .enqueue(domain::UserId::OWNER, f.topic, kind)
            .await
            .unwrap();
        let (service, _) = f.catch_up_services();

        service.map(domain::UserId::OWNER, f.topic).await.unwrap();

        assert_eq!(f.jobs_of(JobKind::SkillBackfill).len(), 0, "{kind:?}");
        assert_eq!(f.skills_state(), domain::SkillsState::None, "{kind:?}");
    }
    // A decomposition of any status, a finished research no longer blocks.
    let f = fixture(vec![]).await;
    f.ready_without_map();
    f.jobs
        .enqueue(domain::UserId::OWNER, f.topic, JobKind::Research)
        .await
        .unwrap();
    f.set_job_status(JobKind::Research, JobStatus::Succeeded);
    let (service, _) = f.catch_up_services();
    service.map(domain::UserId::OWNER, f.topic).await.unwrap();
    assert_eq!(f.jobs_of(JobKind::SkillBackfill).len(), 1);
}

#[tokio::test]
async fn a_failed_decomposition_blocks_the_backfill_too() {
    let f = fixture(vec![]).await;
    f.ready_without_map();
    f.jobs
        .enqueue(domain::UserId::OWNER, f.topic, JobKind::SkillDecomposition)
        .await
        .unwrap();
    f.set_job_status(JobKind::SkillDecomposition, JobStatus::Failed);
    let (service, _) = f.catch_up_services();

    service.map(domain::UserId::OWNER, f.topic).await.unwrap();

    assert_eq!(f.jobs_of(JobKind::SkillBackfill).len(), 0);
}

#[tokio::test]
async fn a_failed_job_insert_leaves_the_state_unchanged_and_stores_no_job() {
    let f = fixture(vec![]).await;
    f.ready_without_map();
    f.repo.0.lock().unwrap().job_insert_fault = Some(false);
    let (service, _) = f.catch_up_services();

    service.map(domain::UserId::OWNER, f.topic).await.unwrap();

    assert_eq!(f.skills_state(), domain::SkillsState::None);
    assert_eq!(f.jobs_of(JobKind::SkillBackfill).len(), 0);
    assert_eq!(f.events.snapshot().len(), 0);
}

#[tokio::test]
async fn a_mission_change_with_an_active_decomposition_moves_the_state_and_adds_no_job() {
    let f = fixture(vec![]).await;
    f.researching();
    f.seed_version_one(domain::SkillsState::Confirmed);
    f.jobs
        .enqueue(domain::UserId::OWNER, f.topic, JobKind::SkillDecomposition)
        .await
        .unwrap();
    f.set_job_status(JobKind::SkillDecomposition, JobStatus::Running);
    let topic = f.repo.0.lock().unwrap().topics[0].clone();

    crate::skill_job::start_after_mission_change(
        &f.jobs,
        f.repo.as_ref(),
        f.events.as_ref(),
        f.clock.as_ref(),
        &topic,
    )
    .await;

    assert_eq!(f.skills_state(), domain::SkillsState::Generating);
    assert_eq!(f.jobs_of(JobKind::SkillDecomposition).len(), 1);
}
