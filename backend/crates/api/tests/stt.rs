//! Dictation endpoints (contract `stt.md`) over the real router, with a fake
//! engine behind the port and, for one case, the real adapter against nothing.

mod common;

use std::sync::{Arc, Mutex};

use api::app::{Limits, build_router};
use application::SttEngines;
use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::TOKEN;
use common::harness::{Harness, Res};
use domain::{AudioStream, OneChunk, TranscriptEvent, TranscriptStream};
use domain::{SpeechTranscriber, SttEngineId, TranscribeError, Transcription};
use infrastructure::{OpenAiSttConfig, OpenAiSttTranscriber};
use serde_json::json;

const WAV: &[u8] = b"RIFF\x24\0\0\0WAVEfmt \x10\0\0\0";

#[derive(Clone)]
enum Mode {
    Hears(&'static str, Option<&'static str>),
    Down,
}

struct Engine {
    mode: Mode,
    /// (bytes received, language asked) of every call.
    calls: Mutex<Vec<(usize, Option<String>)>>,
}

impl Engine {
    fn hear(&self, wav: &[u8], language: Option<&str>) -> Result<Transcription, TranscribeError> {
        self.calls
            .lock()
            .unwrap()
            .push((wav.len(), language.map(str::to_owned)));
        match &self.mode {
            Mode::Hears(text, lang) => Ok(Transcription {
                text: (*text).to_owned(),
                language: lang.map(str::to_owned),
            }),
            Mode::Down => Err(TranscribeError::Unavailable("refused".into())),
        }
    }
}

#[async_trait]
impl SpeechTranscriber for Engine {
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

async fn app_with(engine: Option<Arc<dyn SpeechTranscriber>>) -> Harness {
    let mut h = Harness::new(vec![]).await;
    h.state = h.state.clone().with_stt(engine);
    h.router = build_router(h.state.clone(), Limits::default());
    h
}

fn engine(mode: Mode) -> Arc<Engine> {
    Arc::new(Engine {
        mode,
        calls: Mutex::new(Vec::new()),
    })
}

async fn post(h: &Harness, path: &str, token: Option<&str>, body: Vec<u8>) -> Res {
    let mut req = Request::builder()
        .method(Method::POST)
        .uri(path)
        .header(header::CONTENT_TYPE, "audio/wav");
    if let Some(token) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    h.send(req.body(Body::from(body)).unwrap()).await
}

const PATH: &str = "/api/v1/stt/transcriptions";

#[tokio::test]
async fn with_no_engine_dictation_is_off() {
    let h = app_with(None).await;
    let r = h.get("/api/v1/stt").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        r.body,
        json!({"available": false, "max_seconds": 120, "engines": [], "default_engine": null})
    );

    let r = post(&h, PATH, Some(TOKEN), WAV.to_vec()).await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(r.body["error"]["code"], "stt_unavailable");
}

#[tokio::test]
async fn a_recording_is_transcribed_and_the_language_comes_back() {
    let e = engine(Mode::Hears("Ripassiamo le schede", Some("it")));
    let h = app_with(Some(e.clone())).await;
    assert_eq!(
        h.get("/api/v1/stt").await.body,
        json!({
            "available": true,
            "max_seconds": 120,
            "engines": [{"id": "local", "external": false}],
            "default_engine": "local"
        })
    );

    let r = post(&h, PATH, Some(TOKEN), WAV.to_vec()).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        r.body,
        json!({"text": "Ripassiamo le schede", "language": "it", "engine": "local"})
    );

    // The language asked for is passed to the engine and echoed back.
    let r = post(
        &h,
        &format!("{PATH}?language=en"),
        Some(TOKEN),
        WAV.to_vec(),
    )
    .await;
    assert_eq!(r.body["language"], "en");
    let calls = e.calls.lock().unwrap().clone();
    assert_eq!(calls, [(WAV.len(), None), (WAV.len(), Some("en".into()))]);
}

#[tokio::test]
async fn no_speech_is_a_200_with_empty_text_and_no_language() {
    let h = app_with(Some(engine(Mode::Hears("", None)))).await;
    let r = post(&h, PATH, Some(TOKEN), WAV.to_vec()).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        r.body,
        json!({"text": "", "language": null, "engine": "local"})
    );
}

#[tokio::test]
async fn an_empty_body_or_a_file_that_is_not_a_wav_is_invalid_audio() {
    let e = engine(Mode::Hears("x", None));
    let h = app_with(Some(e.clone())).await;
    for body in [Vec::new(), b"ID3 this is an mp3".to_vec(), b"RIFF".to_vec()] {
        let r = post(&h, PATH, Some(TOKEN), body).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST);
        assert_eq!(r.body["error"]["code"], "invalid_audio");
    }
    assert!(
        e.calls.lock().unwrap().is_empty(),
        "the engine was not asked"
    );
}

#[tokio::test]
async fn a_language_that_is_not_two_lowercase_letters_is_invalid() {
    let h = app_with(Some(engine(Mode::Hears("x", None)))).await;
    for language in ["IT", "ita", "i", "1a", ""] {
        let r = post(
            &h,
            &format!("{PATH}?language={language}"),
            Some(TOKEN),
            WAV.to_vec(),
        )
        .await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{language:?}");
        assert_eq!(r.body["error"]["code"], "invalid_language");
    }
}

#[tokio::test]
async fn a_body_over_5_mib_is_payload_too_large_and_the_limit_is_that_route_only() {
    let h = app_with(Some(engine(Mode::Hears("x", None)))).await;
    let mut big = WAV.to_vec();
    big.resize(5 * 1024 * 1024 + 1, 0);
    let r = post(&h, PATH, Some(TOKEN), big.clone()).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(r.body["error"]["code"], "payload_too_large");

    // Exactly the limit passes (a recording of 120 s is about 3.8 MB).
    big.truncate(5 * 1024 * 1024);
    assert_eq!(
        post(&h, PATH, Some(TOKEN), big).await.status,
        StatusCode::OK
    );

    // Another route keeps the 1 MiB default.
    let r = h
        .request(
            Some(TOKEN),
            Method::POST,
            "/api/v1/folders",
            Some(json!({"name": "x".repeat(2 * 1024 * 1024)})),
        )
        .await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn a_chunked_body_over_5_mib_has_no_content_length_and_is_still_a_json_413() {
    let h = app_with(Some(engine(Mode::Hears("x", None)))).await;
    let chunk = vec![0u8; 1024 * 1024];
    let chunks = (0..6).map(move |_| Ok::<_, std::io::Error>(chunk.clone()));
    let body = Body::from_stream(futures_util::stream::iter(chunks));
    let req = Request::builder()
        .method(Method::POST)
        .uri(PATH)
        .header(header::CONTENT_TYPE, "audio/wav")
        .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
        .body(body)
        .unwrap();
    assert!(req.headers().get(header::CONTENT_LENGTH).is_none());
    let r = h.send(req).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(r.body["error"]["code"], "payload_too_large");
}

#[tokio::test]
async fn an_engine_that_fails_is_stt_unavailable() {
    let h = app_with(Some(engine(Mode::Down))).await;
    let r = post(&h, PATH, Some(TOKEN), WAV.to_vec()).await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(r.body["error"]["code"], "stt_unavailable");
    // A dead engine is not reported by availability (stt.md §2.1).
    assert_eq!(h.get("/api/v1/stt").await.body["available"], true);
}

#[tokio::test]
async fn the_real_adapter_with_nothing_listening_is_stt_unavailable() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let adapter = OpenAiSttTranscriber::new(OpenAiSttConfig::new(url)).unwrap();
    let h = app_with(Some(Arc::new(adapter))).await;
    let r = post(&h, PATH, Some(TOKEN), WAV.to_vec()).await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(r.body["error"]["code"], "stt_unavailable");
}

#[tokio::test]
async fn both_endpoints_need_a_session() {
    let h = app_with(Some(engine(Mode::Hears("x", None)))).await;
    let r = h.request(None, Method::GET, "/api/v1/stt", None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = post(&h, PATH, None, WAV.to_vec()).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert_eq!(r.body["error"]["code"], "unauthorized");
}

// --- Two engines (ADR 0024, stt.md v2) ---

async fn app_with_engines(
    local: Option<Arc<Engine>>,
    elevenlabs: Option<Arc<Engine>>,
    preferred: SttEngineId,
) -> Harness {
    let mut h = Harness::new(vec![]).await;
    let engines = SttEngines {
        local: local.map(|e| e as Arc<dyn SpeechTranscriber>),
        elevenlabs: elevenlabs.map(|e| e as Arc<dyn SpeechTranscriber>),
    };
    h.state = h.state.clone().with_stt_engines(engines, preferred);
    h.router = build_router(h.state.clone(), Limits::default());
    h
}

fn n(e: &Engine) -> usize {
    e.calls.lock().unwrap().len()
}

#[tokio::test]
async fn only_elevenlabs_is_listed_as_external_and_is_the_default_whatever_the_provider() {
    let el = engine(Mode::Hears("da elevenlabs", Some("it")));
    let h = app_with_engines(None, Some(el.clone()), SttEngineId::Local).await;
    assert_eq!(
        h.get("/api/v1/stt").await.body,
        json!({
            "available": true,
            "max_seconds": 120,
            "engines": [{"id": "elevenlabs", "external": true}],
            "default_engine": "elevenlabs"
        })
    );
    let r = post(&h, PATH, Some(TOKEN), WAV.to_vec()).await;
    assert_eq!(r.body["engine"], "elevenlabs");
    assert_eq!(n(&el), 1);
}

#[tokio::test]
async fn with_both_engines_the_provider_sets_the_default_and_the_list_order_is_fixed() {
    for (preferred, expected) in [
        (SttEngineId::Local, "local"),
        (SttEngineId::ElevenLabs, "elevenlabs"),
    ] {
        let local = engine(Mode::Hears("locale", None));
        let el = engine(Mode::Hears("esterno", None));
        let h = app_with_engines(Some(local.clone()), Some(el.clone()), preferred).await;
        let body = h.get("/api/v1/stt").await.body;
        assert_eq!(
            body["engines"],
            json!([
                {"id": "local", "external": false},
                {"id": "elevenlabs", "external": true}
            ])
        );
        assert_eq!(body["default_engine"], expected);
        let r = post(&h, PATH, Some(TOKEN), WAV.to_vec()).await;
        assert_eq!(r.body["engine"], expected);
        // The engine param overrides the default.
        let r = post(
            &h,
            &format!("{PATH}?engine=local"),
            Some(TOKEN),
            WAV.to_vec(),
        )
        .await;
        assert_eq!(r.body["engine"], "local");
        let r = post(
            &h,
            &format!("{PATH}?engine=elevenlabs"),
            Some(TOKEN),
            WAV.to_vec(),
        )
        .await;
        assert_eq!(r.body["engine"], "elevenlabs");
    }
}

#[tokio::test]
async fn a_provider_naming_an_engine_without_a_key_still_serves_with_local() {
    let local = engine(Mode::Hears("locale", None));
    let h = app_with_engines(Some(local), None, SttEngineId::ElevenLabs).await;
    let body = h.get("/api/v1/stt").await.body;
    assert_eq!(body["default_engine"], "local");
    assert_eq!(body["engines"], json!([{"id": "local", "external": false}]));
}

#[tokio::test]
async fn an_unknown_or_unconfigured_engine_is_invalid_engine_and_nothing_is_called() {
    let local = engine(Mode::Hears("x", None));
    let h = app_with_engines(Some(local.clone()), None, SttEngineId::Local).await;
    for bad in ["elevenlabs", "whisper", "Local", ""] {
        let r = post(
            &h,
            &format!("{PATH}?engine={bad}"),
            Some(TOKEN),
            WAV.to_vec(),
        )
        .await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad:?}");
        assert_eq!(r.body["error"]["code"], "invalid_engine");
    }
    assert_eq!(n(&local), 0);
}

#[tokio::test]
async fn an_elevenlabs_failure_falls_back_to_local_and_says_so() {
    let local = engine(Mode::Hears("locale", Some("it")));
    let el = engine(Mode::Down);
    let h = app_with_engines(Some(local.clone()), Some(el.clone()), SttEngineId::Local).await;
    let r = post(
        &h,
        &format!("{PATH}?engine=elevenlabs&language=it"),
        Some(TOKEN),
        WAV.to_vec(),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        r.body,
        json!({"text": "locale", "language": "it", "engine": "local"})
    );
    assert_eq!((n(&el), n(&local)), (1, 1));
}

#[tokio::test]
async fn elevenlabs_failing_without_local_or_with_local_failing_is_stt_unavailable() {
    let el = engine(Mode::Down);
    let h = app_with_engines(None, Some(el), SttEngineId::ElevenLabs).await;
    let r = post(&h, PATH, Some(TOKEN), WAV.to_vec()).await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(r.body["error"]["code"], "stt_unavailable");

    let h = app_with_engines(
        Some(engine(Mode::Down)),
        Some(engine(Mode::Down)),
        SttEngineId::ElevenLabs,
    )
    .await;
    let r = post(&h, PATH, Some(TOKEN), WAV.to_vec()).await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(r.body["error"]["code"], "stt_unavailable");
}

#[tokio::test]
async fn a_local_failure_never_reaches_elevenlabs() {
    let local = engine(Mode::Down);
    let el = engine(Mode::Hears("esterno", None));
    let h = app_with_engines(
        Some(local.clone()),
        Some(el.clone()),
        SttEngineId::ElevenLabs,
    )
    .await;
    for path in [format!("{PATH}?engine=local")] {
        let r = post(&h, &path, Some(TOKEN), WAV.to_vec()).await;
        assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(r.body["error"]["code"], "stt_unavailable");
    }
    assert_eq!((n(&local), n(&el)), (1, 0));

    // Same when local is the server default.
    let h = app_with_engines(Some(local.clone()), Some(el.clone()), SttEngineId::Local).await;
    let r = post(&h, PATH, Some(TOKEN), WAV.to_vec()).await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(n(&el), 0);
}
