//! Voice call bookkeeping endpoints (contract: `calls.md` §4).

use application::CallEnded;
use axum::Json;
use axum::extract::{Path, State};
use axum::routing::post;
use domain::CallId;
use serde::Serialize;
use serde_json::Value;

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiJson, ErrorDetail};
use crate::folders::path_id;
use crate::state::AppState;

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new().route("/calls/{id}/end", post(end))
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
