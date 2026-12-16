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
    Call, CallConversationError, CallConversations, CallId, CallRepository, ConversationDuration,
    LessonId, UserId,
};
use infrastructure::SqliteCallRepository;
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

/// A harness with the call feature on, a call of the owner open since 20
/// minutes before the harness clock, and the fake service.
async fn setup(answer: Result<ConversationDuration, String>) -> (Harness, Arc<Conversations>) {
    let mut h = Harness::new(vec![]).await;
    let fake = Arc::new(Conversations {
        answer,
        asked: Mutex::new(Vec::new()),
    });
    let service = CallService::new(
        Arc::new(SqliteCallRepository::new(h.pool.clone())),
        fake.clone(),
        h.state.clock.clone(),
        120,
    );
    h.state = h.state.clone().with_voice_calls(Arc::new(service));
    h.router = build_router(h.state.clone(), Limits::default());
    seed_call(&h).await;
    (h, fake)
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
