//! `POST /calls/{id}/end` (contract `calls.md` §4).

mod common;

use std::sync::{Arc, Mutex};

use api::app::{Limits, build_router};
use application::CallService;
use async_trait::async_trait;
use axum::http::StatusCode;
use common::TOKEN;
use common::harness::{Harness, T0};
use domain::{
    Call, CallConversationError, CallConversations, CallId, CallRepository, CallTokenError,
    CallTokens, ConversationDuration, IssuedToken, LessonId, UserId,
};
use infrastructure::{
    SqliteCallRepository, SqliteLessonRepository, SqliteTopicRepository, UuidV7Generator,
};
use serde_json::{Value, json};
use uuid::Uuid;

const LESSON: &str = "01933b4e-0000-7000-8000-00000000a001";
const CALL: &str = "01933b4e-0000-7000-8000-00000000c001";
const AT: &str = "2026-11-08T14:00:00.000Z";

struct Conversations {
    answer: Result<ConversationDuration, String>,
    asked: Mutex<Vec<String>>,
}

#[async_trait]
impl CallConversations for Conversations {
    async fn duration(&self, id: &str) -> Result<ConversationDuration, CallConversationError> {
        self.asked.lock().unwrap().push(id.to_owned());
        self.answer.clone().map_err(CallConversationError::Failed)
    }
}

struct Tokens {
    answer: Result<IssuedToken, String>,
    asked: Mutex<usize>,
}

#[async_trait]
impl CallTokens for Tokens {
    async fn issue(&self) -> Result<IssuedToken, CallTokenError> {
        *self.asked.lock().unwrap() += 1;
        self.answer.clone().map_err(CallTokenError::Failed)
    }
}

fn issued() -> IssuedToken {
    IssuedToken {
        token: "tok_secret".to_owned(),
        conversation_id: Some("conv_new".to_owned()),
    }
}

/// A harness with the call feature on, a call of the owner open since 20
/// minutes before the harness clock, and the fake service.
async fn setup(answer: Result<ConversationDuration, String>) -> (Harness, Arc<Conversations>) {
    let (h, fake, _) = setup_with(answer, Ok(issued())).await;
    (h, fake)
}

async fn setup_with(
    answer: Result<ConversationDuration, String>,
    token: Result<IssuedToken, String>,
) -> (Harness, Arc<Conversations>, Arc<Tokens>) {
    let mut h = Harness::new(vec![]).await;
    let fake = Arc::new(Conversations {
        answer,
        asked: Mutex::new(Vec::new()),
    });
    let tokens = Arc::new(Tokens {
        answer: token,
        asked: Mutex::new(0),
    });
    let service = CallService::new(
        Arc::new(SqliteCallRepository::new(h.pool.clone())),
        fake.clone(),
        Arc::new(SqliteLessonRepository::new(h.pool.clone())),
        Arc::new(SqliteTopicRepository::new(h.pool.clone())),
        tokens.clone(),
        Arc::new(UuidV7Generator),
        h.state.clock.clone(),
        120,
    );
    h.state = h.state.clone().with_voice_calls(Arc::new(service));
    h.router = build_router(h.state.clone(), Limits::default());
    seed_call(&h).await;
    (h, fake, tokens)
}

async fn seed_call(h: &Harness) {
    let folder = h.folder(TOKEN, "Lavoro").await;
    let topic = h.topic(TOKEN, &folder, "Rust").await;
    h.sql(
        "INSERT INTO lessons (id, topic_id, number, title, objective, estimated_minutes, catalog_version, \
         mission_version, document, plan, generation_job_id, created_at) \
         VALUES (?, ?, 1, 'Lezione', 'o', 5, 1, 1, '{}', '{}', 'gj1', ?)",
        &[LESSON, &topic, AT],
    )
    .await;
    let call = Call::start(
        CallId::new(Uuid::parse_str(CALL).unwrap()),
        UserId::OWNER,
        LessonId::new(Uuid::parse_str(LESSON).unwrap()),
        T0 - time::Duration::minutes(20),
    );
    SqliteCallRepository::new(h.pool.clone())
        .create(&call)
        .await
        .unwrap();
}

fn end_path(id: &str) -> String {
    format!("/api/v1/calls/{id}/end")
}

#[tokio::test]
async fn ending_a_call_stores_the_duration_of_the_service() {
    let (h, fake) = setup(Ok(ConversationDuration::Ended(734))).await;
    let res = h
        .post(&end_path(CALL), json!({"conversation_id": "conv_abc123"}))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(
        res.body,
        json!({
            "call_id": CALL,
            "duration_seconds": 734,
            "minutes_used_this_month": 13,
            "monthly_threshold_minutes": 120,
            "over_threshold": false
        })
    );
    assert_eq!(*fake.asked.lock().unwrap(), vec!["conv_abc123".to_owned()]);
}

#[tokio::test]
async fn a_null_conversation_id_closes_the_call_with_the_wall_clock() {
    let (h, fake) = setup(Ok(ConversationDuration::Ended(5))).await;
    let res = h
        .post(&end_path(CALL), json!({"conversation_id": null}))
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.body["duration_seconds"], 1200);
    assert!(fake.asked.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_failing_service_still_answers_200() {
    let (h, _) = setup(Err("down".to_owned())).await;
    let res = h
        .post(&end_path(CALL), json!({"conversation_id": "c"}))
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.body["duration_seconds"], 1200);
}

#[tokio::test]
async fn a_repeated_end_answers_the_same_and_asks_nobody() {
    let (h, fake) = setup(Ok(ConversationDuration::Ended(734))).await;
    let first = h
        .post(&end_path(CALL), json!({"conversation_id": "a"}))
        .await;
    let second = h
        .post(&end_path(CALL), json!({"conversation_id": "b"}))
        .await;
    assert_eq!(second.status, StatusCode::OK);
    assert_eq!(first.body, second.body);
    assert_eq!(fake.asked.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_call_of_another_user_or_a_missing_one_is_404() {
    let (h, _) = setup(Ok(ConversationDuration::Ended(1))).await;
    let bea = h.user("bea", false).await;
    let body = Some(json!({"conversation_id": null}));
    let theirs = h
        .request(
            Some(&bea),
            axum::http::Method::POST,
            &end_path(CALL),
            body.clone(),
        )
        .await;
    assert_eq!(theirs.status, StatusCode::NOT_FOUND);
    assert_eq!(theirs.body["error"]["code"], "not_found");
    let missing = h
        .post(
            &end_path("01933b4e-0000-7000-8000-00000000c999"),
            json!({"conversation_id": null}),
        )
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn availability_reports_the_month_of_the_current_user_only() {
    let (h, _) = setup(Ok(ConversationDuration::Ended(734))).await;
    let before = h.get("/api/v1/calls/availability").await;
    assert_eq!(before.status, StatusCode::OK, "{}", before.body);
    assert_eq!(
        before.body,
        json!({
            "available": true,
            "minutes_used_this_month": 0,
            "monthly_threshold_minutes": 120,
            "over_threshold": false,
            "max_duration_seconds": 1800,
        })
    );
    h.post(&end_path(CALL), json!({"conversation_id": "conv_abc123"}))
        .await;
    let after = h.get("/api/v1/calls/availability").await;
    assert_eq!(after.body["minutes_used_this_month"], 13);
    let other = h.user("other", false).await;
    let res = h
        .request(
            Some(&other),
            axum::http::Method::GET,
            "/api/v1/calls/availability",
            None,
        )
        .await;
    assert_eq!(res.body["minutes_used_this_month"], 0);
}

#[tokio::test]
async fn a_bad_conversation_id_is_422() {
    let (h, fake) = setup(Ok(ConversationDuration::Ended(1))).await;
    let long = "x".repeat(129);
    let wide = "é".repeat(128);
    let too_wide = "é".repeat(129);
    let bad: Vec<Value> = vec![
        json!({}),
        json!({"conversation_id": ""}),
        json!({"conversation_id": long}),
        json!({"conversation_id": too_wide}),
        json!({"conversation_id": 5}),
        json!([]),
    ];
    for body in bad {
        let res = h.post(&end_path(CALL), body.clone()).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(res.body["error"]["code"], "validation_failed");
        assert_eq!(
            res.body["error"]["details"],
            json!([{"field": "conversation_id", "issue": "invalid"}])
        );
    }
    assert!(fake.asked.lock().unwrap().is_empty());
    // 128 characters count, even when they take more bytes.
    let ok = h
        .post(&end_path(CALL), json!({"conversation_id": wide}))
        .await;
    assert_eq!(ok.status, StatusCode::OK);
}

#[tokio::test]
async fn a_bad_id_is_400() {
    let (h, _) = setup(Ok(ConversationDuration::Ended(1))).await;
    let res = h
        .post(&end_path("nope"), json!({"conversation_id": null}))
        .await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    assert_eq!(res.body["error"]["code"], "invalid_id");
}

#[tokio::test]
async fn without_the_feature_it_is_503_before_anything_else() {
    let h = Harness::new(vec![]).await;
    for (path, body) in [
        (end_path(CALL), json!({"conversation_id": null})),
        (end_path("nope"), json!({})),
    ] {
        let res = h.post(&path, body).await;
        assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(res.body["error"]["code"], "call_unavailable");
    }
}

#[tokio::test]
async fn one_pass_of_the_closer_closes_a_stale_call_once() {
    // The seeded call is 20 minutes old: not stale yet.
    let (h, fake) = setup(Ok(ConversationDuration::Ended(1))).await;
    let closer = api::call_closer::CallCloser::new(h.state.calls.clone().unwrap());
    assert_eq!(closer.close_once().await, 0);

    h.set_time(T0 + time::Duration::minutes(20));
    assert_eq!(closer.close_once().await, 1);
    assert_eq!(closer.close_once().await, 0);

    let id = CallId::new(Uuid::parse_str(CALL).unwrap());
    let call = SqliteCallRepository::new(h.pool.clone())
        .get(UserId::OWNER, id)
        .await
        .unwrap()
        .unwrap();
    // No conversation id was stored at the start: the limit, and no request.
    assert_eq!(call.duration_seconds, Some(1800));
    assert!(fake.asked.lock().unwrap().is_empty());
}

fn start_path(id: &str) -> String {
    format!("/api/v1/lessons/{id}/call")
}

async fn open_calls(h: &Harness) -> usize {
    SqliteCallRepository::new(h.pool.clone())
        .open_started_before(T0 + time::Duration::days(1))
        .await
        .unwrap()
        .len()
}

#[tokio::test]
async fn starting_a_call_answers_the_contract_with_no_body_and_with_an_empty_object() {
    let (h, _, tokens) = setup_with(Ok(ConversationDuration::Ended(0)), Ok(issued())).await;
    for body in [None, Some(json!({}))] {
        let res = h
            .request(
                Some(TOKEN),
                axum::http::Method::POST,
                &start_path(LESSON),
                body,
            )
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.body);
        let b = &res.body;
        assert!(Uuid::parse_str(b["call_id"].as_str().unwrap()).is_ok());
        assert_eq!(b["conversation_token"], "tok_secret");
        assert_eq!(b["started_at"], "2026-11-08T14:36:01.129Z");
        assert_eq!(b["max_duration_seconds"], 1800);
        // The seeded call is still open: it counts 0.
        assert_eq!(b["minutes_used_this_month"], 0);
        assert_eq!(b["monthly_threshold_minutes"], 120);
        assert_eq!(b["over_threshold"], false);
        let agent = &b["session_config"]["conversation_config_override"]["agent"];
        assert_eq!(agent["language"], "it");
        assert!(
            agent["prompt"]["prompt"]
                .as_str()
                .is_some_and(|p| !p.is_empty())
        );
    }
    assert_eq!(*tokens.asked.lock().unwrap(), 2);
    // The seeded call and the two new ones, all open.
    assert_eq!(open_calls(&h).await, 3);
}

#[tokio::test]
async fn a_call_that_failed_to_get_a_token_is_502_and_stores_nothing() {
    let (h, _, _) = setup_with(Ok(ConversationDuration::Ended(0)), Err("down".to_owned())).await;
    let res = h.post(&start_path(LESSON), json!({})).await;
    assert_eq!(res.status, StatusCode::BAD_GATEWAY);
    assert_eq!(res.body["error"]["code"], "upstream_failed");
    assert_eq!(open_calls(&h).await, 1);
}

#[tokio::test]
async fn starting_is_503_when_the_feature_is_off() {
    let h = Harness::new(vec![]).await;
    let res = h.post(&start_path(LESSON), json!({})).await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(res.body["error"]["code"], "call_unavailable");
}

#[tokio::test]
async fn the_lesson_of_another_user_or_a_missing_one_is_404_and_asks_no_token() {
    let (h, _, tokens) = setup_with(Ok(ConversationDuration::Ended(0)), Ok(issued())).await;
    let bea = h.user("bea", false).await;
    let theirs = h
        .request(
            Some(&bea),
            axum::http::Method::POST,
            &start_path(LESSON),
            None,
        )
        .await;
    assert_eq!(theirs.status, StatusCode::NOT_FOUND);
    assert_eq!(theirs.body["error"]["code"], "not_found");
    let missing = h
        .post(
            &start_path("01933b4e-0000-7000-8000-00000000a999"),
            json!({}),
        )
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(*tokens.asked.lock().unwrap(), 0);
}

#[tokio::test]
async fn starting_with_a_bad_id_is_400() {
    let (h, _, _) = setup_with(Ok(ConversationDuration::Ended(0)), Ok(issued())).await;
    let res = h.post(&start_path("nope"), json!({})).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    assert_eq!(res.body["error"]["code"], "invalid_id");
}
