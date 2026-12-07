//! `GET /ready`: readiness for the orchestration (contract api-conventions
//! section 3). Unlike `/health` (liveness), it says whether the service can
//! do its job: the database answers and the job runner is alive. The speech
//! engines (read-aloud, dictation) are optional and only reported.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use application::Heartbeat;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use domain::{Clock, SpeechSynthesizer, SpeechTranscriber};
use infrastructure::sqlite::{self, Pool};
use serde::Serialize;

use crate::state::AppState;

/// A probe result is reused for this long, so polling `/ready` stays cheap.
const PROBE_CACHE_MS: i64 = 5_000;
const DB_TIMEOUT: Duration = Duration::from_secs(2);
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

/// (unix ms of the probe, answer).
type Seen = Mutex<Option<(i64, bool)>>;

pub struct Readiness {
    pool: Pool,
    heartbeat: Arc<Heartbeat>,
    tts: Option<Arc<dyn SpeechSynthesizer>>,
    stt: Option<Arc<dyn SpeechTranscriber>>,
    clock: Arc<dyn Clock>,
    tts_seen: Seen,
    stt_seen: Seen,
}

#[derive(Serialize)]
pub struct Checks {
    database: &'static str,
    jobs: &'static str,
    tts: &'static str,
    stt: &'static str,
}

#[derive(Serialize)]
pub struct ReadyBody {
    status: &'static str,
    checks: Checks,
}

fn ok_or_down(ok: bool) -> &'static str {
    if ok { "ok" } else { "down" }
}

impl Readiness {
    #[must_use]
    pub fn new(
        pool: Pool,
        heartbeat: Arc<Heartbeat>,
        tts: Option<Arc<dyn SpeechSynthesizer>>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            pool,
            heartbeat,
            tts,
            stt: None,
            clock,
            tts_seen: Mutex::new(None),
            stt_seen: Mutex::new(None),
        }
    }

    /// The same checks plus the dictation engine, with a fresh probe cache.
    #[must_use]
    pub fn with_stt(&self, stt: Option<Arc<dyn SpeechTranscriber>>) -> Self {
        Self {
            pool: self.pool.clone(),
            heartbeat: self.heartbeat.clone(),
            tts: self.tts.clone(),
            stt,
            clock: self.clock.clone(),
            tts_seen: Mutex::new(None),
            stt_seen: Mutex::new(None),
        }
    }

    pub async fn check(&self) -> (StatusCode, ReadyBody) {
        let database = tokio::time::timeout(DB_TIMEOUT, sqlite::ping(&self.pool))
            .await
            .unwrap_or(false);
        let jobs = self.heartbeat.is_alive(self.clock.now());
        let tts = match &self.tts {
            None => "disabled",
            Some(engine) => ok_or_down(self.cached(&self.tts_seen, engine.is_up()).await),
        };
        let stt = match &self.stt {
            None => "disabled",
            Some(engine) => ok_or_down(self.cached(&self.stt_seen, engine.is_up()).await),
        };
        let ready = database && jobs;
        let status = if ready {
            StatusCode::OK
        } else {
            StatusCode::SERVICE_UNAVAILABLE
        };
        let body = ReadyBody {
            status: if ready { "ready" } else { "not_ready" },
            checks: Checks {
                database: ok_or_down(database),
                jobs: ok_or_down(jobs),
                tts,
                stt,
            },
        };
        (status, body)
    }

    /// Answer of `probe`, reused for a few seconds (the probe itself is not
    /// polled while the cached answer is fresh).
    async fn cached(&self, seen: &Seen, probe: impl Future<Output = bool>) -> bool {
        let now =
            i64::try_from(self.clock.now().unix_timestamp_nanos() / 1_000_000).unwrap_or(i64::MAX);
        if let Ok(seen) = seen.lock()
            && let Some((at, up)) = *seen
            && (0..PROBE_CACHE_MS).contains(&now.saturating_sub(at))
        {
            return up;
        }
        let up = tokio::time::timeout(PROBE_TIMEOUT, probe)
            .await
            .unwrap_or(false);
        if let Ok(mut seen) = seen.lock() {
            *seen = Some((now, up));
        }
        up
    }
}

/// `GET /ready`, public. The 503 has the same body with `not_ready`, not the
/// error shape of section 7.
pub async fn ready(State(state): State<AppState>) -> Response {
    let (status, body) = state.ready.check().await;
    let mut response = (status, Json(body)).into_response();
    response
        .extensions_mut()
        .insert(crate::middleware::KeepBody);
    response
}
