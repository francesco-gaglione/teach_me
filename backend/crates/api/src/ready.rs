//! `GET /ready`: readiness for the orchestration (contract api-conventions
//! section 3). Unlike `/health` (liveness), it says whether the service can
//! do its job: the database answers and the job runner is alive. The speech
//! engines (read-aloud, dictation) are optional and only reported.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use application::Heartbeat;
use application::{ClipCache, SttEngines};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use domain::{Clock, SpeechSynthesizer, SpeechTranscriber, SttEngineId};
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
    /// The configured dictation engines (local first), each with its own
    /// probe cache.
    stt: Vec<SttProbe>,
    clock: Arc<dyn Clock>,
    tts_seen: Seen,
    /// The `ElevenLabs` engine and its probe cache; `checks.tts_engines`.
    tts_external: Option<(Arc<dyn SpeechSynthesizer>, Seen)>,
    /// Knows the monthly cap of the `ElevenLabs` engine.
    clips: Option<Arc<ClipCache>>,
}

struct SttProbe {
    id: SttEngineId,
    engine: Arc<dyn SpeechTranscriber>,
    seen: Seen,
}

#[derive(Serialize)]
pub struct Checks {
    database: &'static str,
    jobs: &'static str,
    tts: &'static str,
    stt: &'static str,
    /// One entry per configured engine; absent when there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    stt_engines: Option<SttEngineChecks>,
    /// One entry per speech engine; absent when read-aloud is off.
    #[serde(skip_serializing_if = "Option::is_none")]
    tts_engines: Option<TtsEngineChecks>,
}

#[derive(Serialize)]
pub struct TtsEngineChecks {
    local: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    elevenlabs: Option<&'static str>,
}

#[derive(Serialize)]
pub struct SttEngineChecks {
    #[serde(skip_serializing_if = "Option::is_none")]
    local: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    elevenlabs: Option<&'static str>,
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
            stt: Vec::new(),
            clock,
            tts_seen: Mutex::new(None),
            tts_external: None,
            clips: None,
        }
    }

    /// Adds the `ElevenLabs` speech engine to `checks.tts_engines`.
    #[must_use]
    pub fn with_external_tts(mut self, engine: Arc<dyn SpeechSynthesizer>) -> Self {
        self.tts_external = Some((engine, Mutex::new(None)));
        self
    }

    /// The cache that knows whether the monthly cap is used up.
    #[must_use]
    pub fn with_clip_cache(mut self, clips: Arc<ClipCache>) -> Self {
        self.clips = Some(clips);
        self
    }

    /// The same checks plus the dictation engines, with fresh probe caches.
    #[must_use]
    pub fn with_stt(&self, stt: &SttEngines) -> Self {
        Self {
            pool: self.pool.clone(),
            heartbeat: self.heartbeat.clone(),
            tts: self.tts.clone(),
            stt: stt
                .configured()
                .into_iter()
                .map(|(id, engine)| SttProbe {
                    id,
                    engine,
                    seen: Mutex::new(None),
                })
                .collect(),
            clock: self.clock.clone(),
            tts_seen: Mutex::new(None),
            tts_external: self
                .tts_external
                .as_ref()
                .map(|(engine, _)| (engine.clone(), Mutex::new(None))),
            clips: self.clips.clone(),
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
        let tts_engines = match &self.tts {
            None => None,
            Some(_) => Some(TtsEngineChecks {
                local: tts,
                elevenlabs: self.external_tts().await,
            }),
        };
        let mut stt_engines = SttEngineChecks {
            local: None,
            elevenlabs: None,
        };
        let mut any_up = false;
        for probe in &self.stt {
            let up = self.cached(&probe.seen, probe.engine.is_up()).await;
            any_up |= up;
            match probe.id {
                SttEngineId::Local => stt_engines.local = Some(ok_or_down(up)),
                SttEngineId::ElevenLabs => stt_engines.elevenlabs = Some(ok_or_down(up)),
            }
        }
        let stt = if self.stt.is_empty() {
            "disabled"
        } else {
            ok_or_down(any_up)
        };
        let stt_engines = (!self.stt.is_empty()).then_some(stt_engines);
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
                stt_engines,
                tts_engines,
            },
        };
        (status, body)
    }

    /// `ElevenLabs` state: the cap is known without a call, so it comes first
    /// and a spent month does not probe the service. `down` while the voice
    /// list is empty.
    async fn external_tts(&self) -> Option<&'static str> {
        let (engine, seen) = self.tts_external.as_ref()?;
        // No voice list yet (or none in Italian): the engine is not on offer,
        // whatever the service says. Nothing is probed.
        if engine.voices().is_empty() {
            return Some("down");
        }
        if let Some(clips) = &self.clips
            && clips.cap_reached().await.unwrap_or(false)
        {
            return Some("cap_reached");
        }
        Some(ok_or_down(self.cached(seen, engine.is_up()).await))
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
