//! The connection of a voice call: who may open it, the exchange it carries
//! and what closing it stores.

mod common;

use std::time::Duration;

use api::call_ws::CallLiveness;
use api::state::AppOptions;
use axum::http::{Method, StatusCode};
use common::Step;
use common::TOKEN;
use common::call::{
    Client, Frame, HEARD, connect, refusal_code, says, seed_lesson, serve, start_call, with_calls,
};
use common::harness::{Harness, T0};
use domain::llm::{LlmError, MessageRole, Part};
use serde_json::json;

const MISSING: &str = "01933b4e-0000-7000-8000-00000000c999";

/// A served harness with calls on, a started call and these model replies.
async fn setup(scripts: Vec<Vec<Step>>) -> (Harness, String, String) {
    setup_with(scripts, AppOptions::default()).await
}

async fn setup_with(scripts: Vec<Vec<Step>>, options: AppOptions) -> (Harness, String, String) {
    let mut h = Harness::with_options(scripts, options).await;
    with_calls(&mut h);
    let lesson = seed_lesson(&h).await;
    let call = start_call(&h, lesson).await;
    let base = serve(&h).await;
    (h, base, call)
}

async fn open(base: &str, call: &str) -> Client {
    connect(base, call, Some(TOKEN))
        .await
        .unwrap_or_else(|status| panic!("{}: {status}", "refused"))
}

async fn refused(base: &str, call: &str, token: Option<&str>) -> u16 {
    connect(base, call, token).await.err().expect("accepted")
}

/// What the end request answers, which for a closed call is what is stored.
async fn stored_seconds(h: &Harness, call: &str) -> u64 {
    let path = format!("/api/v1/calls/{call}/end");
    let res = h.request(Some(TOKEN), Method::POST, &path, None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    res.body["duration_seconds"].as_u64().unwrap()
}

#[tokio::test]
async fn only_the_owner_of_an_open_call_gets_a_connection() {
    let (h, base, call) = setup(vec![says("Ciao.")]).await;
    let bea = h.user("bea", true).await;
    assert_eq!(refused(&base, &call, None).await, 401);
    assert_eq!(refused(&base, &call, Some(&bea)).await, 404);
    assert_eq!(refused(&base, MISSING, Some(TOKEN)).await, 404);
    assert_eq!(refused(&base, "nope", Some(TOKEN)).await, 400);

    let mut client = open(&base, &call).await;
    client.sentence(1, 1, "Ciao.").await;
    assert_eq!(refused(&base, &call, Some(TOKEN)).await, 409);
}

#[tokio::test]
async fn a_closed_or_late_call_is_refused_before_the_upgrade() {
    let (h, base, call) = setup(vec![]).await;
    assert_eq!(stored_seconds(&h, &call).await, 0);
    assert_eq!(refused(&base, &call, Some(TOKEN)).await, 409);

    let late = start_call(&h, "01933b4e-0000-7000-8000-00000000a001").await;
    h.set_time(T0 + time::Duration::minutes(6));
    assert_eq!(refused(&base, &late, Some(TOKEN)).await, 409);
}

#[tokio::test]
async fn a_request_that_cannot_upgrade_leaves_the_call_connectable() {
    let (h, base, call) = setup(vec![says("Ciao.")]).await;
    let res = h.get(&format!("/api/v1/calls/{call}/ws")).await;
    assert!(res.status.is_client_error(), "{}", res.status);
    open(&base, &call).await.sentence(1, 1, "Ciao.").await;
}

#[tokio::test]
async fn the_teacher_opens_and_answers_what_the_learner_says() {
    let (h, base, call) = setup(vec![says("Ciao. Iniziamo."), says("È un prestito.")]).await;
    let mut client = open(&base, &call).await;
    client.sentence(1, 1, "Ciao.").await;
    client.sentence(1, 2, "Iniziamo.").await;
    client.turn_end(1).await;

    // Reserved and unknown events are ignored.
    client.send(json!({"type": "speech_started"})).await;
    client
        .send(json!({"type": "playback_finished", "turn": 1}))
        .await;
    client.utterance().await;
    client.sentence(2, 1, "È un prestito.").await;
    client.turn_end(2).await;

    let requests = h.llm.requests.lock().unwrap();
    assert_eq!(
        requests[1].api_key.as_ref().unwrap().expose(),
        "sk-test-owner"
    );
    let last = requests[1].messages.last().unwrap();
    assert_eq!(last.parts, vec![Part::Text(HEARD.to_owned())]);
}

#[tokio::test]
async fn a_tool_call_goes_to_the_app_and_its_result_to_the_model() {
    let tool = Step::Tool {
        id: "t1",
        name: "show_block",
        input: json!({"block_id": "b1"}),
    };
    let (h, base, call) = setup(vec![vec![tool], says("Guarda qui.")]).await;
    let mut client = open(&base, &call).await;
    assert_eq!(
        client.event().await,
        json!({"type": "tool_call", "id": "t1", "name": "show_block",
               "arguments": {"block_id": "b1"}})
    );
    client
        .send(json!({"type": "tool_result", "id": "t1", "result": "ok"}))
        .await;
    client.sentence(1, 1, "Guarda qui.").await;
    client.turn_end(1).await;

    let requests = h.llm.requests.lock().unwrap();
    let last = requests[1].messages.last().unwrap();
    assert_eq!(last.role, MessageRole::User);
    assert!(matches!(&last.parts[0], Part::ToolResult { content, .. } if content == "ok"));
}

#[tokio::test]
async fn closing_the_socket_stores_the_measured_duration() {
    let (h, base, call) = setup(vec![says("Ciao.")]).await;
    let mut client = open(&base, &call).await;
    client.sentence(1, 1, "Ciao.").await;
    client.turn_end(1).await;
    h.set_time(T0 + time::Duration::seconds(90));
    client.close().await;

    wait_for_minutes(&h, 2).await;
    h.set_time(T0 + time::Duration::seconds(900));
    assert_eq!(stored_seconds(&h, &call).await, 90);
}

#[tokio::test]
async fn the_app_ending_on_the_socket_is_answered_and_stored() {
    let (h, base, call) = setup(vec![says("Ciao.")]).await;
    let mut client = open(&base, &call).await;
    client.sentence(1, 1, "Ciao.").await;
    client.turn_end(1).await;
    h.set_time(T0 + time::Duration::seconds(30));
    client.send(json!({"type": "end"})).await;
    assert_eq!(
        client.event().await,
        json!({"type": "end", "reason": "app"})
    );
    assert_eq!(client.next().await, Frame::Closed);
    h.set_time(T0 + time::Duration::seconds(900));
    assert_eq!(stored_seconds(&h, &call).await, 30);
}

#[tokio::test]
async fn the_end_request_stops_a_live_session() {
    let (h, base, call) = setup(vec![says("Ciao.")]).await;
    let mut client = open(&base, &call).await;
    client.sentence(1, 1, "Ciao.").await;
    client.turn_end(1).await;
    h.set_time(T0 + time::Duration::seconds(45));
    assert_eq!(stored_seconds(&h, &call).await, 45);
    assert_eq!(
        client.event().await,
        json!({"type": "end", "reason": "app"})
    );
    assert_eq!(client.next().await, Frame::Closed);
}

#[tokio::test]
async fn the_stale_pass_stops_a_live_session() {
    let (h, base, call) = setup(vec![says("Ciao.")]).await;
    let mut client = open(&base, &call).await;
    client.sentence(1, 1, "Ciao.").await;
    client.turn_end(1).await;
    h.set_time(T0 + time::Duration::minutes(36));
    let closer = api::call_closer::CallCloser::new(h.state.calls.clone().unwrap());
    assert_eq!(closer.close_once().await, 1);
    assert_eq!(
        client.event().await,
        json!({"type": "end", "reason": "error"})
    );
    assert_eq!(client.next().await, Frame::Closed);
}

#[tokio::test]
async fn connecting_without_an_llm_key_is_409() {
    let (h, base, call) = setup(vec![says("Ciao.")]).await;
    let removed = h
        .request(Some(TOKEN), Method::DELETE, "/api/v1/me/llm-key", None)
        .await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.body);
    assert_eq!(refused(&base, &call, Some(TOKEN)).await, 409);
    assert_eq!(refusal_code(&base, &call).await, "llm_key_missing");
}

#[tokio::test]
async fn a_provider_failure_is_a_failed_turn_before_its_end() {
    let failure = Step::Fail(LlmError::Overloaded);
    let (_h, base, call) = setup(vec![says("Ciao."), vec![failure]]).await;
    let mut client = open(&base, &call).await;
    client.sentence(1, 1, "Ciao.").await;
    client.turn_end(1).await;
    client
        .send(json!({"type": "playback_finished", "turn": 1}))
        .await;
    client.utterance().await;
    assert_eq!(
        client.event().await,
        json!({"type": "turn_failed", "turn": 2})
    );
    client.turn_end(2).await;
}

fn end_call(reason: &'static str) -> Step {
    Step::Tool {
        id: "t9",
        name: "end_call",
        input: json!({"reason": reason}),
    }
}

/// Answers the `end_call` the client was just sent.
async fn hang_up(client: &mut Client) {
    assert_eq!(client.event().await["name"], "end_call");
    client
        .send(json!({"type": "tool_result", "id": "t9", "result": "ok"}))
        .await;
}

#[tokio::test]
async fn the_teacher_ending_waits_for_the_goodbye_to_be_played() {
    let goodbye = vec![Step::Delta("Arrivederci."), end_call("lesson_finished")];
    let (_h, base, call) = setup(vec![goodbye]).await;
    let mut client = open(&base, &call).await;
    client.sentence(1, 1, "Arrivederci.").await;
    hang_up(&mut client).await;
    client.turn_end(1).await;
    client
        .send(json!({"type": "playback_finished", "turn": 1}))
        .await;
    assert_eq!(
        client.event().await,
        json!({"type": "end", "reason": "teacher"})
    );
    assert_eq!(client.next().await, Frame::Closed);
}

#[tokio::test]
async fn an_end_for_the_time_limit_says_so() {
    let (_h, base, call) = setup(vec![says("Ciao."), vec![end_call("time_limit")]]).await;
    let mut client = open(&base, &call).await;
    client.sentence(1, 1, "Ciao.").await;
    client.turn_end(1).await;
    client
        .send(json!({"type": "app_message", "text": "[time_limit]"}))
        .await;
    hang_up(&mut client).await;
    client.turn_end(2).await;
    assert_eq!(
        client.event().await,
        json!({"type": "end", "reason": "time_limit"})
    );
}

#[tokio::test]
async fn a_text_frame_that_is_too_long_is_ignored() {
    let (h, base, call) = setup(vec![says("Ciao."), says("Eccomi.")]).await;
    let mut client = open(&base, &call).await;
    client.sentence(1, 1, "Ciao.").await;
    client.turn_end(1).await;
    client
        .send(json!({"type": "app_message", "text": "x".repeat(16 * 1024)}))
        .await;
    client
        .send(json!({"type": "app_message", "text": "[pause_check]"}))
        .await;
    client.sentence(2, 1, "Eccomi.").await;
    client.turn_end(2).await;
    let requests = h.llm.requests.lock().unwrap();
    let last = requests[1].messages.last().unwrap();
    assert_eq!(last.parts, vec![Part::Text("[pause_check]".to_owned())]);
}

fn quick_liveness() -> AppOptions {
    AppOptions {
        call_liveness: CallLiveness {
            ping_every: Duration::from_millis(50),
            idle_after: Duration::from_millis(400),
        },
        ..AppOptions::default()
    }
}

#[tokio::test]
async fn an_app_that_answers_the_pings_stays_connected() {
    let (_h, base, call) = setup_with(vec![says("Ciao."), says("Eccomi.")], quick_liveness()).await;
    let mut client = open(&base, &call).await;
    client.sentence(1, 1, "Ciao.").await;
    client.turn_end(1).await;
    client.stay(Duration::from_millis(1200)).await;
    client
        .send(json!({"type": "app_message", "text": "[pause_check]"}))
        .await;
    client.sentence(2, 1, "Eccomi.").await;
}

#[tokio::test]
async fn a_silent_app_is_dropped_and_its_call_stored() {
    let (h, base, call) = setup_with(vec![says("Ciao.")], quick_liveness()).await;
    let mut client = open(&base, &call).await;
    client.sentence(1, 1, "Ciao.").await;
    client.turn_end(1).await;
    h.set_time(T0 + time::Duration::seconds(90));
    // Not read from here on, so no ping is answered, and never closed.
    wait_for_minutes(&h, 2).await;
    h.set_time(T0 + time::Duration::seconds(900));
    assert_eq!(stored_seconds(&h, &call).await, 90);
    drop(client);
}

/// The server closes a call after its socket: wait for it, not for us.
async fn wait_for_minutes(h: &Harness, minutes: u64) {
    for _ in 0..500 {
        let month = h.get("/api/v1/calls/availability").await;
        if month.body["minutes_used_this_month"] == minutes {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the call was not closed");
}
