//! Dictation endpoints (contract: `stt.md` §2–3). The recording is held in
//! memory for the length of the request and is never written anywhere; neither
//! it nor the transcript is logged.

use application::DictationError;
use axum::Json;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::routing::{get, post};
use domain::SttEngineId;
use serde::{Deserialize, Serialize};

use crate::auth::AuthUser;
use crate::error::{ApiError, ApiQuery};
use crate::state::AppState;

/// `GET /stt`: an ordinary route (REST timeout and limit).
pub fn routes() -> axum::Router<AppState> {
    axum::Router::new().route("/stt", get(availability))
}

/// The transcription is kept apart: it has its own body limit and timeout (an
/// engine on a CPU takes tens of seconds), both applied by `app::assemble`.
pub fn transcription_routes() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/stt/transcriptions", post(transcribe))
        // The size is limited by the layer `assemble` adds; axum's own 2 MB
        // default would stop a recording of two minutes of PCM.
        .layer(DefaultBodyLimit::disable())
}

#[derive(Serialize)]
struct EngineDto {
    id: &'static str,
    external: bool,
}

#[derive(Serialize)]
struct AvailabilityDto {
    available: bool,
    max_seconds: u32,
    engines: Vec<EngineDto>,
    default_engine: Option<&'static str>,
}

async fn availability(
    State(state): State<AppState>,
    AuthUser(_): AuthUser,
) -> Json<AvailabilityDto> {
    let a = state.dictation.availability();
    Json(AvailabilityDto {
        available: a.available,
        max_seconds: a.max_seconds,
        engines: a
            .engines
            .iter()
            .map(|e| EngineDto {
                id: e.as_str(),
                external: e.is_external(),
            })
            .collect(),
        default_engine: a.default_engine.map(SttEngineId::as_str),
    })
}

#[derive(Deserialize)]
pub(crate) struct TranscriptionQuery {
    language: Option<String>,
    engine: Option<String>,
}

#[derive(Serialize)]
struct TranscriptionDto {
    text: String,
    language: Option<String>,
    engine: &'static str,
}

impl From<DictationError> for ApiError {
    fn from(e: DictationError) -> Self {
        match e {
            DictationError::InvalidAudio => Self::InvalidAudio,
            DictationError::InvalidLanguage => Self::InvalidLanguage,
            DictationError::InvalidEngine => Self::InvalidEngine,
            DictationError::Off => Self::SttUnavailable,
            DictationError::Engine(e) => {
                // Only the kind of failure: the engine's words stay out of the log.
                tracing::warn!(error = %e, "dictation engine failed");
                Self::SttUnavailable
            }
        }
    }
}

async fn transcribe(
    State(state): State<AppState>,
    AuthUser(_): AuthUser,
    ApiQuery(query): ApiQuery<TranscriptionQuery>,
    body: Bytes,
) -> Result<Json<TranscriptionDto>, ApiError> {
    let heard = state
        .dictation
        .transcribe(&body, query.language.as_deref(), query.engine.as_deref())
        .await?;
    Ok(Json(TranscriptionDto {
        text: heard.text,
        language: heard.language,
        engine: heard.engine.as_str(),
    }))
}
