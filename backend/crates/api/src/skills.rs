//! `/topics/{id}/skills` endpoints (contract: skills §3-§5, §10).

use application::{BranchView, SkillMapView, SkillView};
use axum::Json;
use axum::extract::{Path, State};
use axum::routing::{get, post};
use domain::TopicId;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiJson};
use crate::folders::path_id;
use crate::health::format_instant;
use crate::state::AppState;

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/topics/{id}/skills", get(show))
        .route("/topics/{id}/skills/confirm", post(confirm))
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
            branches: m.branches.iter().map(BranchDto::from).collect(),
            final_assessment: FinalAssessmentDto {
                status: m.final_assessment.as_str(),
                available_at: None,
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
