//! `/topics/{id}/skills` endpoints (contract: skills §3-§5, §10).

use crate::tutor_sessions::TutorSessionDto;
use application::{BranchView, SkillMapView, SkillView, StartOutcome};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use domain::{CheckVia, NextStep, NextStepKind, RequestedAction, SkillKey, TopicId};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiJson, ErrorDetail};
use crate::folders::path_id;
use crate::health::format_instant;
use crate::jobs::JobDto;
use crate::state::AppState;

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/topics/{id}/skills", get(show))
        .route("/topics/{id}/skills/confirm", post(confirm))
        .route("/topics/{id}/next-step", get(next_step))
        .route("/topics/{id}/next-step/start", post(start_step))
}

#[derive(Serialize)]
struct SkillMapDto {
    topic_id: String,
    version: Option<u32>,
    status: &'static str,
    structure: &'static str,
    tutoring_mode: &'static str,
    target_level: u8,
    completion: &'static str,
    average_percent: u8,
    branches: Vec<BranchDto>,
    final_assessment: FinalAssessmentDto,
    job_id: Option<String>,
    proposed_at: Option<String>,
    confirmed_at: Option<String>,
}

#[derive(Serialize)]
struct FinalAssessmentDto {
    status: &'static str,
    available_at: Option<String>,
}

#[derive(Serialize)]
struct BranchDto {
    key: String,
    name: String,
    position: u32,
    status: &'static str,
    average_percent: u8,
    weakest_skill_key: Option<String>,
    skills: Vec<SkillDto>,
}

/// `last_demoted_at` is internal and never leaves the backend.
#[derive(Serialize)]
struct SkillDto {
    key: String,
    branch_key: String,
    name: String,
    description: String,
    position: u32,
    status: &'static str,
    level: u8,
    peak_level: u8,
    estimated: bool,
    percent: u8,
    below_target: bool,
    last_checked_at: Option<String>,
    level_changed_at: Option<String>,
    recheck_due_at: Option<String>,
}

impl From<&SkillView> for SkillDto {
    fn from(v: &SkillView) -> Self {
        let s = &v.skill;
        Self {
            key: s.key.to_string(),
            branch_key: s.branch_key.to_string(),
            name: s.name.clone(),
            description: s.description.clone(),
            position: s.position,
            status: s.status.as_str(),
            level: s.level.get(),
            peak_level: s.peak_level.get(),
            estimated: s.estimated,
            percent: v.percent,
            below_target: v.below_target,
            last_checked_at: s.last_checked_at.map(format_instant),
            level_changed_at: s.level_changed_at.map(format_instant),
            recheck_due_at: s.recheck_due_at.map(format_instant),
        }
    }
}

impl From<&BranchView> for BranchDto {
    fn from(b: &BranchView) -> Self {
        Self {
            key: b.key.to_string(),
            name: b.name.clone(),
            position: b.position,
            status: b.status.as_str(),
            average_percent: b.average_percent,
            weakest_skill_key: b.weakest_skill_key.as_ref().map(ToString::to_string),
            skills: b.skills.iter().map(SkillDto::from).collect(),
        }
    }
}

impl From<&SkillMapView> for SkillMapDto {
    fn from(m: &SkillMapView) -> Self {
        Self {
            topic_id: m.topic_id.to_string(),
            version: m.version,
            status: m.status.as_str(),
            structure: m.structure.as_str(),
            tutoring_mode: m.tutoring_mode.as_str(),
            target_level: m.target_level.get(),
            completion: m.completion.as_str(),
            average_percent: m.average_percent,
            branches: m.branches.iter().map(BranchDto::from).collect(),
            final_assessment: FinalAssessmentDto {
                status: m.final_assessment.as_str(),
                available_at: m.final_assessment_available_at.map(format_instant),
            },
            job_id: m.job_id.map(|j| j.to_string()),
            proposed_at: m.proposed_at.map(format_instant),
            confirmed_at: m.confirmed_at.map(format_instant),
        }
    }
}

async fn show(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
) -> Result<Json<SkillMapDto>, ApiError> {
    let id = TopicId::new(path_id(&id)?);
    Ok(Json(SkillMapDto::from(&state.skills.map(user, id).await?)))
}

/// `{ "version": <integer >= 1> }`. Anything else in `version` reaches the use
/// case as `None` and is reported as `{field: "version", issue: "invalid"}`,
/// like the mission confirmation.
fn version_of(body: &Map<String, Value>) -> Option<u32> {
    body.get("version")?
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .filter(|v| *v >= 1)
}

async fn confirm(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
    body: Result<ApiJson<Map<String, Value>>, ApiError>,
) -> Result<Json<SkillMapDto>, ApiError> {
    // Same order as the other endpoints: path id, existence, then the body.
    let id = TopicId::new(path_id(&id)?);
    state.topics.get(user, id).await?;
    let ApiJson(body) = body?;
    let map = state.skills.confirm(user, id, version_of(&body)).await?;
    Ok(Json(SkillMapDto::from(&map)))
}

/// `NextStep` of `skills.md` §9: every field is always present, `null` when
/// it does not apply.
#[derive(Serialize)]
struct NextStepDto {
    kind: &'static str,
    reason: &'static str,
    branch_key: Option<String>,
    skill_key: Option<String>,
    lesson_id: Option<String>,
    job_id: Option<String>,
    available_at: Option<String>,
    due_count: Option<u32>,
    via: Vec<&'static str>,
    default_via: Option<&'static str>,
}

impl From<&NextStep> for NextStepDto {
    fn from(s: &NextStep) -> Self {
        Self {
            kind: s.kind.as_str(),
            reason: s.reason.as_str(),
            branch_key: s.branch_key.as_ref().map(ToString::to_string),
            skill_key: s.skill_key.as_ref().map(ToString::to_string),
            lesson_id: s.lesson_id.map(|l| l.to_string()),
            job_id: s.job_id.map(|j| j.to_string()),
            available_at: s.available_at.map(format_instant),
            due_count: s.due_count,
            via: s.via.iter().map(|v| v.as_str()).collect(),
            default_via: s.default_via.map(domain::CheckVia::as_str),
        }
    }
}

async fn next_step(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
) -> Result<Json<NextStepDto>, ApiError> {
    let id = TopicId::new(path_id(&id)?);
    Ok(Json(NextStepDto::from(
        &state.next_step.next(user, id).await?,
    )))
}

/// `{"kind", "branch_key", "via"}` of `start`. `branch_key` and `via` may
/// be absent or `null`; a value that is not one of the contract's is
/// `invalid`. Whether the kind can be started at all is the use case's
/// check (`skills.md` §10 check 1).
fn parse_start_body(body: &Map<String, Value>) -> Result<RequestedAction, ApiError> {
    let optional = |name: &str| match body.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        Some(_) => Err(()),
    };
    let kind = match body.get("kind") {
        Some(Value::String(s)) => NextStepKind::parse(s),
        _ => None,
    };
    let branch_key = optional("branch_key").map(|v| v.map(SkillKey::parse));
    let via = optional("via").map(|v| v.map(str::parse::<CheckVia>));
    let mut bad: Vec<&'static str> = Vec::new();
    if kind.is_none() {
        bad.push("kind");
    }
    if !matches!(&branch_key, Ok(None | Some(Ok(_)))) {
        bad.push("branch_key");
    }
    if !matches!(&via, Ok(None | Some(Ok(_)))) {
        bad.push("via");
    }
    if let (Some(kind), Ok(branch_key), Ok(via)) = (kind, branch_key, via)
        && bad.is_empty()
    {
        return Ok(RequestedAction {
            kind,
            branch_key: branch_key.and_then(Result::ok),
            via: via.and_then(Result::ok),
        });
    }
    Err(ApiError::Validation(
        bad.into_iter()
            .map(|field| ErrorDetail {
                field: field.to_owned(),
                issue: "invalid".to_owned(),
            })
            .collect(),
    ))
}

#[derive(Serialize)]
struct StartDto {
    via: &'static str,
    job: JobDto,
}

#[derive(Serialize)]
struct StartChatDto {
    via: &'static str,
    session: TutorSessionDto,
}

fn chat_start(status: StatusCode, session: &domain::TutorSession) -> Response {
    (
        status,
        Json(StartChatDto {
            via: "chat",
            session: TutorSessionDto::from(session),
        }),
    )
        .into_response()
}

async fn start_step(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(id): Path<String>,
    body: Result<ApiJson<Map<String, Value>>, ApiError>,
) -> Result<Response, ApiError> {
    // Same order as the other endpoints: path id, existence, then the body.
    let id = TopicId::new(path_id(&id)?);
    state.topics.get(user, id).await?;
    let ApiJson(body) = body?;
    let action = parse_start_body(&body)?;
    match state.step_starter.start(user, id, action).await? {
        StartOutcome::Lesson(job) => Ok((
            StatusCode::ACCEPTED,
            Json(StartDto {
                via: "lesson",
                job: JobDto::from(&job),
            }),
        )
            .into_response()),
        // A resume answers 200, as `POST /tutor-sessions` does for an open exam.
        StartOutcome::Chat(session) => Ok(chat_start(StatusCode::CREATED, &session)),
        StartOutcome::ChatResumed(session) => Ok(chat_start(StatusCode::OK, &session)),
    }
}
