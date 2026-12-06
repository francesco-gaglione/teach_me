//! `/topics/{id}/tutor-sessions` endpoints (contract: chat §6.1).

use application::OpenedSession;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use domain::{OpenedFrom, SessionResult, TopicId, TutorSession, TutorSessionId};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiJson, ErrorDetail};
use crate::folders::path_id;
use crate::health::format_instant;
use crate::state::AppState;

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/topics/{id}/tutor-sessions", post(open))
        .route("/topics/{id}/tutor-sessions/current", get(current))
        .route(
            "/topics/{id}/tutor-sessions/{session_id}/abandon",
            post(abandon),
        )
}

#[derive(Serialize)]
struct LevelChangeDto {
    skill_key: String,
    from: u8,
    to: u8,
}

#[derive(Serialize)]
struct ResultDto {
    passed: Option<bool>,
    level_changes: Vec<LevelChangeDto>,
    pending_count: u32,
}

impl From<&SessionResult> for ResultDto {
    fn from(r: &SessionResult) -> Self {
        Self {
            passed: r.passed,
            level_changes: r
                .level_changes
                .iter()
                .map(|c| LevelChangeDto {
                    skill_key: c.skill_key.as_str().to_owned(),
                    from: c.from.get(),
                    to: c.to.get(),
                })
                .collect(),
            pending_count: r.pending_count,
        }
    }
}

/// The `TutorSession` of chat.md §6.1. `for_recheck` and `last_message_at`
/// are internal and not shown; absent values are explicit nulls.
#[derive(Serialize)]
pub struct TutorSessionDto {
    id: String,
    topic_id: String,
    mode: &'static str,
    assessment_kind: Option<&'static str>,
    branch_key: Option<String>,
    opened_from: &'static str,
    status: &'static str,
    result: Option<ResultDto>,
    preparation_job_id: Option<String>,
    created_at: String,
    finished_at: Option<String>,
}

impl From<&TutorSession> for TutorSessionDto {
    fn from(s: &TutorSession) -> Self {
        Self {
            id: s.id.to_string(),
            topic_id: s.topic_id.to_string(),
            mode: s.mode.as_str(),
            assessment_kind: s.assessment_kind.map(domain::AssessmentKind::as_str),
            branch_key: s.branch_key.as_ref().map(|k| k.as_str().to_owned()),
            opened_from: s.opened_from.as_str(),
            status: s.status.as_str(),
            result: s.result.as_ref().map(ResultDto::from),
            preparation_job_id: s.preparation_job_id.map(|j| j.to_string()),
            created_at: format_instant(s.created_at),
            finished_at: s.finished_at.map(format_instant),
        }
    }
}

fn invalid(field: &str) -> ApiError {
    ApiError::Validation(vec![ErrorDetail {
        field: field.to_owned(),
        issue: "invalid".to_owned(),
    }])
}

/// `opened_from` is required and one of the values a person's action can
/// open: `next_step` belongs to `next-step/start`, which is the only way to
/// create the sessions it opens.
fn parse_opened_from(body: &Map<String, Value>) -> Result<OpenedFrom, ApiError> {
    let parsed = match body.get("opened_from") {
        Some(Value::String(s)) => s.parse::<OpenedFrom>().ok(),
        _ => None,
    };
    match parsed {
        Some(OpenedFrom::NextStep) | None => Err(invalid("opened_from")),
        Some(from) => Ok(from),
    }
}

async fn open(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(topic_id): Path<String>,
    body: Result<ApiJson<Map<String, Value>>, ApiError>,
) -> Result<Response, ApiError> {
    // Same order as the other endpoints: path id, existence, then the body.
    let topic_id = TopicId::new(path_id(&topic_id)?);
    state.topics.get(user, topic_id).await?;
    let ApiJson(body) = body?;
    let opened_from = parse_opened_from(&body)?;
    let OpenedSession { session, created } = state
        .tutor_sessions
        .open(user, topic_id, opened_from)
        .await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(TutorSessionDto::from(&session))).into_response())
}

async fn current(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(topic_id): Path<String>,
) -> Result<Json<TutorSessionDto>, ApiError> {
    let topic_id = TopicId::new(path_id(&topic_id)?);
    let session = state.tutor_sessions.current(user, topic_id).await?;
    Ok(Json(TutorSessionDto::from(&session)))
}

async fn abandon(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path((topic_id, session_id)): Path<(String, String)>,
) -> Result<Json<TutorSessionDto>, ApiError> {
    let topic_id = TopicId::new(path_id(&topic_id)?);
    let session_id = TutorSessionId::new(path_id(&session_id)?);
    let session = state
        .tutor_sessions
        .abandon(user, topic_id, session_id)
        .await?;
    Ok(Json(TutorSessionDto::from(&session)))
}
