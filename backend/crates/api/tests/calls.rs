//! Voice call endpoints: start, end, availability and the stale-call pass.

mod common;

use std::sync::Arc;

use api::app::{Limits, build_router};
use api::state::AppOptions;
use application::{CallService, ClipCache, ExternalEngine};
use axum::http::StatusCode;
use common::TOKEN;
use common::harness::{Harness, T0};
use domain::{
    AudioStream, Call, CallId, CallRepository, LessonId, LlmUsageRepository, SpeechTranscriber,
    TranscribeError, TranscriptStream, TtsUsage, UserId,
};
use infrastructure::{
    ElevenLabsSynthesizer, ElevenLabsTtsConfig, FsClipStore, Qwen3TtsConfig, Qwen3TtsSynthesizer,
    Secret, SqliteCallRepository, SqliteClipRepository, SqliteLessonRepository,
    SqliteLlmUsageRepository, SqliteTopicRepository, SqliteTtsUsage, UuidV7Generator, parse_voices,
};
use serde_json::{Value, json};
use uuid::Uuid;

/// The bookkeeping tests open no connection, so nothing is ever transcribed.
struct Unheard;

#[async_trait::async_trait]
impl SpeechTranscriber for Unheard {
    async fn transcribe_stream(
        &self,
        _audio: AudioStream,
        _language: Option<&str>,
    ) -> Result<TranscriptStream, TranscribeError> {
        Err(TranscribeError::Unavailable("unused".into()))
    }
}

const LESSON: &str = "01933b4e-0000-7000-8000-00000000a001";
const CALL: &str = "01933b4e-0000-7000-8000-00000000c001";
const AT: &str = "2026-11-08T14:00:00.000Z";
/// The harness clock's month, and the TTS character cap of the tests.
const MONTH: &str = "2026-11";
const CAP: u64 = 100;

/// The read-aloud cache with a capped remote engine; neither engine is ever
/// asked to speak.
fn speech(h: &Harness) -> Arc<ClipCache> {
    let local = Qwen3TtsSynthesizer::new(Qwen3TtsConfig::new(
        "http://127.0.0.1:9".to_owned(),
        parse_voices("vivian:Vivian"),
        "vivian".to_owned(),
    ))
    .unwrap();
    let remote = ElevenLabsSynthesizer::new(ElevenLabsTtsConfig::new(
        Secret::new("xi-key").unwrap(),
        Vec::new(),
        "",
    ))
    .unwrap();
    let store = FsClipStore::new(std::env::temp_dir().join("teach_me_calls_unused"));
    Arc::new(
        ClipCache::new(
            Arc::new(local),
            Arc::new(SqliteClipRepository::new(h.pool.clone())),
            Arc::new(store),
            h.state.clock.clone(),
            Arc::new(UuidV7Generator),
        )
        .with_external(
            ExternalEngine {
                synthesizer: Arc::new(remote),
                usage: Arc::new(SqliteTtsUsage::new(h.pool.clone())),
                monthly_chars: CAP,
            },
            true,
        ),
    )
}

async fn use_chars(h: &Harness, chars: u64) {
    SqliteTtsUsage::new(h.pool.clone())
        .add_chars(MONTH, chars)
        .await
        .unwrap();
}

/// A harness with the call feature on and a call of the owner, started 20
/// minutes before the harness clock and not yet connected.
async fn setup() -> Harness {
    setup_with_options(AppOptions::default()).await
}

async fn setup_with_options(options: AppOptions) -> Harness {
    let mut h = Harness::with_options(vec![], options).await;
    let service = CallService::new(
        Arc::new(SqliteCallRepository::new(h.pool.clone())),
        Arc::new(SqliteLessonRepository::new(h.pool.clone())),
        Arc::new(SqliteTopicRepository::new(h.pool.clone())),
        h.state.keys.clone(),
        speech(&h),
        Arc::new(UuidV7Generator),
        h.state.clock.clone(),
        120,
    );
    h.state = h
        .state
        .clone()
        .with_voice_calls(Arc::new(service), Arc::new(Unheard), speech(&h));
    h.router = build_router(h.state.clone(), Limits::default());
    seed_call(&h).await;
    h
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

fn call_id() -> CallId {
    CallId::new(Uuid::parse_str(CALL).unwrap())
}

/// When the seeded call started.
fn started() -> time::OffsetDateTime {
    T0 - time::Duration::minutes(20)
}

/// Opens the connection of the seeded call as soon as it started.
async fn connect_call(h: &Harness) {
    h.set_time(started());
    h.state
        .calls
        .as_ref()
        .unwrap()
        .mark_connected(UserId::OWNER, call_id())
        .await
        .unwrap();
}

/// The owner's end request, with no body.
async fn end_call(h: &Harness, path: &str) -> common::harness::Res {
    h.request(Some(TOKEN), axum::http::Method::POST, path, None)
        .await
}

#[tokio::test]
async fn ending_a_connected_call_stores_the_measured_duration() {
    let h = setup().await;
    connect_call(&h).await;
    h.set_time(started() + time::Duration::minutes(10));
    let res = end_call(&h, &end_path(CALL)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(
        res.body,
        json!({
            "call_id": CALL,
            "duration_seconds": 600,
            "minutes_used_this_month": 10,
            "monthly_threshold_minutes": 120,
            "over_threshold": false
        })
    );
}

#[tokio::test]
async fn ending_a_call_that_never_connected_stores_zero() {
    let h = setup().await;
    let res = end_call(&h, &end_path(CALL)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(res.body["duration_seconds"], 0);
    assert_eq!(res.body["minutes_used_this_month"], 0);
}

#[tokio::test]
async fn a_repeated_end_answers_the_same() {
    let h = setup().await;
    connect_call(&h).await;
    h.set_time(started() + time::Duration::minutes(10));
    let first = end_call(&h, &end_path(CALL)).await;
    h.set_time(started() + time::Duration::minutes(20));
    let second = end_call(&h, &end_path(CALL)).await;
    assert_eq!(second.status, StatusCode::OK);
    assert_eq!(first.body, second.body);
}

#[tokio::test]
async fn a_call_of_another_user_or_a_missing_one_is_404() {
    let h = setup().await;
    let bea = h.user("bea", false).await;
    let theirs = h
        .request(Some(&bea), axum::http::Method::POST, &end_path(CALL), None)
        .await;
    assert_eq!(theirs.status, StatusCode::NOT_FOUND);
    assert_eq!(theirs.body["error"]["code"], "not_found");
    let missing = end_call(&h, &end_path("01933b4e-0000-7000-8000-00000000c999")).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn availability_reports_the_month_of_the_current_user_only() {
    let h = setup().await;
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
    connect_call(&h).await;
    h.set_time(started() + time::Duration::minutes(13));
    end_call(&h, &end_path(CALL)).await;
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
async fn a_bad_id_is_400() {
    let h = setup().await;
    let res = end_call(&h, &end_path("nope")).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    assert_eq!(res.body["error"]["code"], "invalid_id");
}

#[tokio::test]
async fn without_the_feature_it_is_503_before_anything_else() {
    let h = Harness::new(vec![]).await;
    for path in [end_path(CALL), end_path("nope")] {
        let res = end_call(&h, &path).await;
        assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(res.body["error"]["code"], "call_unavailable");
    }
}

#[tokio::test]
async fn one_pass_of_the_closer_closes_a_never_connected_stale_call_with_zero() {
    // The seeded call is 20 minutes old: not stale yet.
    let h = setup().await;
    let closer = api::call_closer::CallCloser::new(h.state.calls.clone().unwrap());
    assert_eq!(closer.close_once().await, 0);

    h.set_time(T0 + time::Duration::minutes(20));
    assert_eq!(closer.close_once().await, 1);
    assert_eq!(closer.close_once().await, 0);

    let call = SqliteCallRepository::new(h.pool.clone())
        .get(UserId::OWNER, call_id())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(call.duration_seconds, Some(0));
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
async fn starting_a_call_answers_with_no_provider_token_or_configuration() {
    let h = setup().await;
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
        let call_id = res.body["call_id"].as_str().unwrap().to_owned();
        assert!(Uuid::parse_str(&call_id).is_ok());
        assert_eq!(
            res.body,
            json!({
                "call_id": call_id,
                "started_at": "2026-11-08T14:36:01.129Z",
                "max_duration_seconds": 1800,
                // The seeded call is still open: it counts 0.
                "minutes_used_this_month": 0,
                "monthly_threshold_minutes": 120,
                "over_threshold": false
            })
        );
    }
    // The seeded call and the two new ones, all open.
    assert_eq!(open_calls(&h).await, 3);
}

#[tokio::test]
async fn starting_without_an_llm_key_is_409_and_stores_nothing() {
    let h = setup().await;
    let removed = h
        .request(
            Some(TOKEN),
            axum::http::Method::DELETE,
            "/api/v1/me/llm-key",
            None,
        )
        .await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.body);
    let res = h.post(&start_path(LESSON), json!({})).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.body);
    assert_eq!(res.body["error"]["code"], "llm_key_missing");
    assert_eq!(open_calls(&h).await, 1);
}

#[tokio::test]
async fn starting_with_a_spent_llm_budget_is_429_and_stores_nothing() {
    let options = AppOptions {
        daily_llm_tokens: 100,
        ..AppOptions::default()
    };
    let h = setup_with_options(options).await;
    SqliteLlmUsageRepository::new(h.pool.clone())
        .add_tokens(UserId::OWNER, T0.date(), 100)
        .await
        .unwrap();
    let res = h.post(&start_path(LESSON), json!({})).await;
    assert_eq!(res.status, StatusCode::TOO_MANY_REQUESTS, "{}", res.body);
    assert_eq!(res.body["error"]["code"], "llm_budget_exceeded");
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
async fn the_lesson_of_another_user_or_a_missing_one_is_404_and_stores_nothing() {
    let h = setup().await;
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
    assert_eq!(open_calls(&h).await, 1);
}

#[tokio::test]
async fn starting_with_a_bad_id_is_400() {
    let h = setup().await;
    let res = h.post(&start_path("nope"), json!({})).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    assert_eq!(res.body["error"]["code"], "invalid_id");
}

#[tokio::test]
async fn availability_is_false_when_the_feature_is_off() {
    let h = Harness::new(vec![]).await;
    let res = h.get("/api/v1/calls/availability").await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(res.body, unavailable());
}

#[tokio::test]
async fn a_reached_tts_cap_offers_no_call_but_still_ends_one() {
    let h = setup().await;
    use_chars(&h, CAP - 1).await;
    let below = h.get("/api/v1/calls/availability").await;
    assert_eq!(below.body["available"], true, "{}", below.body);

    use_chars(&h, 1).await;
    let res = h.get("/api/v1/calls/availability").await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.body);
    assert_eq!(res.body, unavailable());
    let start = h.post(&start_path(LESSON), json!({})).await;
    assert_eq!(start.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(start.body["error"]["code"], "call_unavailable");
    assert_eq!(open_calls(&h).await, 1);

    // The call opened before the cap was reached is closed as usual.
    let end = end_call(&h, &end_path(CALL)).await;
    assert_eq!(end.status, StatusCode::OK, "{}", end.body);
}

fn unavailable() -> Value {
    json!({
        "available": false,
        "minutes_used_this_month": null,
        "monthly_threshold_minutes": null,
        "over_threshold": false,
        "max_duration_seconds": 1800,
    })
}
