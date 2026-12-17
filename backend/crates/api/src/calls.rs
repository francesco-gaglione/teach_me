//! Voice call bookkeeping endpoints (contract: `calls.md` §4).

use application::{CallEnded, CallStarted, MAX_CALL_SECONDS};
use axum::Json;
use axum::extract::{Path, State};
use axum::routing::{get, post};
use domain::{CallId, LessonId};
use serde::Serialize;
use serde_json::Value;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiJson, ErrorDetail};
use crate::folders::path_id;
use crate::health::format_instant;
use crate::state::AppState;

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/calls/availability", get(availability))
        .route("/calls/{id}/end", post(end))
        .route("/lessons/{id}/call", post(start))
}

#[derive(Serialize)]
struct AvailabilityDto {
    available: bool,
    minutes_used_this_month: Option<u64>,
    monthly_threshold_minutes: Option<u32>,
    over_threshold: bool,
    max_duration_seconds: u32,
}

/// Never fails because the feature is off (`calls.md` §2.1): the app asks
/// this to decide whether to show the button at all.
async fn availability(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
) -> Result<Json<AvailabilityDto>, ApiError> {
    let dto = match state.calls.as_ref() {
        Some(calls) => {
            let a = calls.availability(user).await?;
            AvailabilityDto {
                available: true,
                minutes_used_this_month: Some(a.minutes_used_this_month),
                monthly_threshold_minutes: Some(a.monthly_threshold_minutes),
                over_threshold: a.over_threshold,
                max_duration_seconds: MAX_CALL_SECONDS,
            }
        }
        None => AvailabilityDto {
            available: false,
            minutes_used_this_month: None,
            monthly_threshold_minutes: None,
            over_threshold: false,
            max_duration_seconds: MAX_CALL_SECONDS,
        },
    };
    Ok(Json(dto))
}

#[derive(Serialize)]
struct StartedDto {
    call_id: String,
    conversation_token: String,
    session_config: Value,
    started_at: String,
    max_duration_seconds: u32,
    minutes_used_this_month: u64,
    monthly_threshold_minutes: u32,
    over_threshold: bool,
}

impl From<CallStarted> for StartedDto {
    fn from(s: CallStarted) -> Self {
        Self {
            call_id: s.call_id.to_string(),
            conversation_token: s.conversation_token,
            session_config: s.session_config,
            started_at: format_instant(s.started_at),
            max_duration_seconds: s.max_duration_seconds,
            minutes_used_this_month: s.minutes_used_this_month,
            monthly_threshold_minutes: s.monthly_threshold_minutes,
            over_threshold: s.over_threshold,
        }
    }
}

/// The request has no body to read (`calls.md` §3.1): an empty one and `{}`
/// are both fine because the body is never looked at. Order of §3.2: the
/// feature, the id, the lesson, the token.
async fn start(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(lesson_id): Path<String>,
) -> Result<Json<StartedDto>, ApiError> {
    let calls = state.calls.as_ref().ok_or(ApiError::CallUnavailable)?;
    let lesson = LessonId::new(path_id(&lesson_id)?);
    let started = calls.start(user, lesson).await?;
    Ok(Json(StartedDto::from(started)))
}

#[derive(Serialize)]
struct EndedDto {
    call_id: String,
    duration_seconds: u32,
    minutes_used_this_month: u64,
    monthly_threshold_minutes: u32,
    over_threshold: bool,
}

impl From<&CallEnded> for EndedDto {
    fn from(e: &CallEnded) -> Self {
        Self {
            call_id: e.call_id.to_string(),
            duration_seconds: e.duration_seconds,
            minutes_used_this_month: e.minutes_used_this_month,
            monthly_threshold_minutes: e.monthly_threshold_minutes,
            over_threshold: e.over_threshold,
        }
    }
}

fn invalid_conversation_id() -> ApiError {
    ApiError::Validation(vec![ErrorDetail {
        field: "conversation_id".to_owned(),
        issue: "invalid".to_owned(),
    }])
}

/// `conversation_id` is required: a missing field is not the same as an
/// explicit `null`, which is why the body is read as a value. 1–128
/// characters, counted as characters and not bytes.
fn conversation_id(body: &Value) -> Result<Option<&str>, ApiError> {
    match body.get("conversation_id") {
        Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if (1..=128).contains(&s.chars().count()) => Ok(Some(s)),
        _ => Err(invalid_conversation_id()),
    }
}

async fn end(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(call_id): Path<String>,
    body: Result<ApiJson<Value>, ApiError>,
) -> Result<Json<EndedDto>, ApiError> {
    // Order of `calls.md` §4.2: the feature, the id, the body, then the call.
    let calls = state.calls.as_ref().ok_or(ApiError::CallUnavailable)?;
    let call_id = CallId::new(path_id(&call_id)?);
    let ApiJson(body) = body?;
    let conversation = conversation_id(&body)?;
    let ended = calls.end(user, call_id, conversation).await?;
    Ok(Json(EndedDto::from(&ended)))
}
