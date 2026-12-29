//! `GET /ready` (contract api-conventions section 3) over the real router.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use api::app::{Limits, build_router};
use api::state::{AppOptions, AppState, AudioSetup, DocumentSetup};
use application::{AudioSettings, ExternalEngine};
use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use domain::TranscriptEvent;
use domain::TtsUsage;
use domain::{AudioStream, Chunks, OneChunk, SpeechStream, TranscriptStream, join_text};
use domain::{Clock, IdGenerator};
use domain::{ContentLanguage, EngineInfo, SpeechError, SpeechSynthesizer, SynthesizedClip, Voice};
use domain::{SpeechTranscriber, TranscribeError, Transcription};
use http_body_util::BodyExt;
use infrastructure::FsClipStore;
use infrastructure::SqliteTtsUsage;
use infrastructure::sqlite;
use serde_json::{Value, json};
use std::sync::Mutex;
use time::macros::datetime;
use time::{Duration, OffsetDateTime};
use tower::ServiceExt;
use uuid::Uuid;

struct Engine {
    info: EngineInfo,
    voices: Vec<Voice>,
    up: bool,
    probes: AtomicUsize,
}

impl Engine {
    // Same shape as the fakes that keep state and can fail.
    #[allow(clippy::unused_self)]
    fn speak(&self, _: &str, _: &str, _: ContentLanguage) -> Result<SynthesizedClip, SpeechError> {
        Err(SpeechError::Unavailable("test".into()))
    }
}

#[async_trait]
impl SpeechSynthesizer for Engine {
    fn engine(&self) -> &EngineInfo {
        &self.info
    }
    fn voices(&self) -> std::sync::Arc<[Voice]> {
        self.voices.clone().into()
    }
    fn default_voice(&self) -> String {
        "v".to_owned()
    }
    async fn is_up(&self) -> bool {
        self.probes.fetch_add(1, Ordering::SeqCst);
        self.up
    }
    async fn synthesize_stream(
        &self,
        text: Box<dyn Chunks<String>>,
        voice: &str,
        language: ContentLanguage,
    ) -> Result<SpeechStream, SpeechError> {
        let text = join_text(text).await;
        Ok(OneChunk::boxed(Ok(self.speak(&text, voice, language)?)))
    }
}

struct TestClock(Mutex<OffsetDateTime>);
impl Clock for TestClock {
    fn now(&self) -> OffsetDateTime {
        *self.0.lock().unwrap()
    }
}
struct Ids;
impl IdGenerator for Ids {
    fn new_id(&self) -> Uuid {
        Uuid::now_v7()
    }
}

struct App {
    router: axum::Router,
    state: AppState,
    pool: sqlite::Pool,
    clock: Arc<TestClock>,
    engine: Option<Arc<Engine>>,
}

impl App {
    async fn new(tts_up: Option<bool>) -> Self {
        let pool = sqlite::connect("sqlite::memory:").await.unwrap();
        sqlite::migrate(&pool).await.unwrap();
        let clock = Arc::new(TestClock(Mutex::new(datetime!(2026-11-22 10:00 UTC))));
        let engine = tts_up.map(|up| {
            Arc::new(Engine {
                info: EngineInfo {
                    engine: "fake".into(),
                    model: "m".into(),
                    params: "p".into(),
                },
                voices: vec![Voice {
                    id: "v".into(),
                    label: "V".into(),
                }],
                up,
                probes: AtomicUsize::new(0),
            })
        });
        let audio = match &engine {
            Some(engine) => {
                let dir = std::env::temp_dir().join(format!("teach_me_ready_{}", Uuid::now_v7()));
                let store = FsClipStore::new(dir);
                store.prepare().await.unwrap();
                Some(AudioSetup {
                    synthesizer: engine.clone(),
                    store: Arc::new(store),
                    settings: AudioSettings::default(),
                    external: None,
                    default_external: false,
                })
            }
            None => None,
        };
        let state = AppState::with_audio(
            clock.clone(),
            Arc::new(Ids),
            common::auth(),
            &pool,
            common::ScriptedLlm::with(vec![]),
            AppOptions::default(),
            DocumentSetup::unavailable(),
            audio,
        );
        Self {
            router: build_router(state.clone(), Limits::default()),
            state,
            pool,
            clock,
            engine,
        }
    }

    fn advance(&self, secs: i64) {
        let mut now = self.clock.0.lock().unwrap();
        *now += Duration::seconds(secs);
    }

    /// No credentials: the endpoint is public.
    async fn ready(&self) -> (StatusCode, Value) {
        let req = Request::builder()
            .uri("/ready")
            .body(Body::empty())
            .unwrap();
        let res = self.router.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    fn beat(&self) {
        self.state.heartbeat.beat(self.clock.now());
    }
}

#[tokio::test]
async fn not_ready_until_the_job_runner_has_beaten() {
    let app = App::new(None).await;
    let (status, body) = app.ready().await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        body,
        json!({"status": "not_ready", "checks": {"database": "ok", "jobs": "down", "tts": "disabled", "stt": "disabled"}})
    );

    app.beat();
    let (status, body) = app.ready().await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({"status": "ready", "checks": {"database": "ok", "jobs": "ok", "tts": "disabled", "stt": "disabled"}})
    );
}

#[tokio::test]
async fn a_runner_that_stops_beating_makes_the_service_not_ready() {
    let app = App::new(None).await;
    app.beat();
    app.advance(25);
    assert_eq!(app.ready().await.0, StatusCode::OK, "within the tolerance");
    app.advance(10);
    let (status, body) = app.ready().await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["checks"]["jobs"], "down");
}

#[tokio::test]
async fn a_database_that_does_not_answer_makes_the_service_not_ready() {
    let app = App::new(None).await;
    app.beat();
    app.pool.close().await;
    let (status, body) = app.ready().await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["status"], "not_ready");
    assert_eq!(body["checks"]["database"], "down");
}

#[tokio::test]
async fn a_speech_engine_that_is_down_is_reported_but_does_not_block_readiness() {
    let app = App::new(Some(false)).await;
    app.beat();
    let (status, body) = app.ready().await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "ready");
    assert_eq!(body["checks"]["tts"], "down");
}

#[tokio::test]
async fn the_speech_probe_is_cached_for_a_few_seconds() {
    let app = App::new(Some(true)).await;
    app.beat();
    let probes = || app.engine.as_ref().unwrap().probes.load(Ordering::SeqCst);
    let (_, body) = app.ready().await;
    assert_eq!(body["checks"]["tts"], "ok");
    app.ready().await;
    assert_eq!(probes(), 1, "the second call reuses the answer");
    app.advance(6);
    app.beat();
    app.ready().await;
    assert_eq!(probes(), 2);
}

/// Both speech engines; `used` is how many characters this month already
/// counts (the cap is 100).
async fn with_two_engines(local_up: bool, el_up: bool, used: u64) -> App {
    with_two_engines_voices(local_up, el_up, used, true).await
}

/// `el_listed`: whether the `ElevenLabs` voice list has arrived.
async fn with_two_engines_voices(local_up: bool, el_up: bool, used: u64, el_listed: bool) -> App {
    let engine = |id: &str, up| {
        let listed = el_listed || id == "local";
        Arc::new(Engine {
            info: EngineInfo {
                engine: id.into(),
                model: "m".into(),
                params: "p".into(),
            },
            voices: if listed {
                vec![Voice {
                    id: format!("{id}.v"),
                    label: "V".into(),
                }]
            } else {
                Vec::new()
            },
            up,
            probes: AtomicUsize::new(0),
        })
    };
    let local = engine("local", local_up);
    let external = engine("elevenlabs", el_up);
    let pool = sqlite::connect("sqlite::memory:").await.unwrap();
    sqlite::migrate(&pool).await.unwrap();
    let clock = Arc::new(TestClock(Mutex::new(datetime!(2026-11-22 10:00 UTC))));
    let usage = SqliteTtsUsage::new(pool.clone());
    usage.add_chars("2026-11", used).await.unwrap();
    let dir = std::env::temp_dir().join(format!("teach_me_ready_{}", Uuid::now_v7()));
    let store = FsClipStore::new(dir);
    store.prepare().await.unwrap();
    let state = AppState::with_audio(
        clock.clone(),
        Arc::new(Ids),
        common::auth(),
        &pool,
        common::ScriptedLlm::with(vec![]),
        AppOptions::default(),
        DocumentSetup::unavailable(),
        Some(AudioSetup {
            synthesizer: local.clone(),
            store: Arc::new(store),
            settings: AudioSettings::default(),
            external: Some(ExternalEngine {
                synthesizer: external.clone(),
                usage: Arc::new(usage),
                monthly_chars: 100,
            }),
            default_external: false,
        }),
    );
    state.heartbeat.beat(clock.now());
    App {
        router: build_router(state.clone(), Limits::default()),
        state,
        pool,
        clock,
        engine: Some(external),
    }
}

#[tokio::test]
async fn tts_engines_reports_each_engine_and_never_blocks_readiness() {
    for (local_up, el_up, used, local, el) in [
        (true, true, 0, "ok", "ok"),
        (false, true, 99, "down", "ok"),
        (true, false, 0, "ok", "down"),
        (true, true, 100, "ok", "cap_reached"),
        (false, false, 250, "down", "cap_reached"),
    ] {
        let app = with_two_engines(local_up, el_up, used).await;
        let (status, body) = app.ready().await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["status"], "ready");
        assert_eq!(
            body["checks"]["tts_engines"],
            json!({"local": local, "elevenlabs": el})
        );
        assert_eq!(
            body["checks"]["tts"], local,
            "checks.tts is the local engine"
        );
    }
}

#[tokio::test]
async fn elevenlabs_is_down_and_not_probed_while_its_voice_list_is_empty() {
    // Up and under the cap, but nothing to offer yet.
    let app = with_two_engines_voices(true, true, 0, false).await;
    let (status, body) = app.ready().await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["checks"]["tts_engines"],
        json!({"local": "ok", "elevenlabs": "down"})
    );
    assert_eq!(
        app.engine.as_ref().unwrap().probes.load(Ordering::SeqCst),
        0
    );
}

#[tokio::test]
async fn a_spent_month_does_not_probe_elevenlabs() {
    let app = with_two_engines(true, true, 100).await;
    app.ready().await;
    assert_eq!(
        app.engine.as_ref().unwrap().probes.load(Ordering::SeqCst),
        0
    );
}

#[tokio::test]
async fn tts_engines_has_only_the_local_entry_without_elevenlabs_and_is_absent_when_off() {
    let app = App::new(Some(true)).await;
    app.beat();
    let (_, body) = app.ready().await;
    assert_eq!(body["checks"]["tts_engines"], json!({"local": "ok"}));

    let off = App::new(None).await;
    off.beat();
    let (_, body) = off.ready().await;
    assert!(body["checks"].get("tts_engines").is_none());
    assert_eq!(body["checks"]["tts"], "disabled");
}

struct Dictation {
    up: bool,
    probes: AtomicUsize,
}

impl Dictation {
    // Same shape as the fakes that keep state and can fail.
    #[allow(clippy::unused_self)]
    fn hear(&self, _: &[u8], _: Option<&str>) -> Result<Transcription, TranscribeError> {
        Err(TranscribeError::Unavailable("test".into()))
    }
}

#[async_trait]
impl SpeechTranscriber for Dictation {
    async fn is_up(&self) -> bool {
        self.probes.fetch_add(1, Ordering::SeqCst);
        self.up
    }
    async fn transcribe_stream(
        &self,
        audio: AudioStream,
        language: Option<&str>,
    ) -> Result<TranscriptStream, TranscribeError> {
        let wav = audio.into_wav().await;
        Ok(OneChunk::boxed(Ok(TranscriptEvent::Final(
            self.hear(&wav, language)?,
        ))))
    }
}

async fn with_dictation(up: bool) -> (App, Arc<Dictation>) {
    let mut app = App::new(None).await;
    let engine = Arc::new(Dictation {
        up,
        probes: AtomicUsize::new(0),
    });
    app.state = app.state.clone().with_stt(Some(engine.clone()));
    app.router = build_router(app.state.clone(), Limits::default());
    app.beat();
    (app, engine)
}

#[tokio::test]
async fn the_dictation_engine_is_reported_and_never_blocks_readiness() {
    let (app, _) = with_dictation(true).await;
    let (status, body) = app.ready().await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["checks"]["stt"], "ok");
    assert_eq!(body["checks"]["tts"], "disabled");

    let (app, _) = with_dictation(false).await;
    let (status, body) = app.ready().await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "ready");
    assert_eq!(body["checks"]["stt"], "down");
}

#[tokio::test]
async fn the_dictation_probe_is_cached_for_a_few_seconds() {
    let (app, engine) = with_dictation(true).await;
    let probes = || engine.probes.load(Ordering::SeqCst);
    app.ready().await;
    app.ready().await;
    assert_eq!(probes(), 1, "the second call reuses the answer");
    app.advance(6);
    app.beat();
    app.ready().await;
    assert_eq!(probes(), 2);
}

#[tokio::test]
async fn each_dictation_engine_is_reported_and_the_aggregate_is_ok_if_any_is_up() {
    for (local_up, el_up, stt, local, el) in [
        (true, true, "ok", "ok", "ok"),
        (false, true, "ok", "down", "ok"),
        (true, false, "ok", "ok", "down"),
        (false, false, "down", "down", "down"),
    ] {
        let mut app = App::new(None).await;
        let mk = |up| -> Arc<dyn SpeechTranscriber> {
            Arc::new(Dictation {
                up,
                probes: AtomicUsize::new(0),
            })
        };
        app.state = app.state.clone().with_stt_engines(
            application::SttEngines {
                local: Some(mk(local_up)),
                elevenlabs: Some(mk(el_up)),
            },
            domain::SttEngineId::Local,
        );
        app.router = build_router(app.state.clone(), Limits::default());
        app.beat();
        let (status, body) = app.ready().await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["checks"]["stt"], stt);
        assert_eq!(
            body["checks"]["stt_engines"],
            json!({"local": local, "elevenlabs": el})
        );
    }
}

#[tokio::test]
async fn stt_engines_lists_only_the_configured_ones_and_is_absent_with_none() {
    let (app, _) = with_dictation(true).await;
    let (_, body) = app.ready().await;
    assert_eq!(body["checks"]["stt_engines"], json!({"local": "ok"}));

    let app = App::new(None).await;
    app.beat();
    let (_, body) = app.ready().await;
    assert!(body["checks"].get("stt_engines").is_none());
}
