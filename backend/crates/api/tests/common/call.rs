//! A server with voice calls on, over fake speech engines and the scripted
//! model, and a WebSocket client for its call connection.
#![allow(dead_code)]

use std::sync::Arc;
use std::time::Duration;

use api::app::{Limits, build_router};
use application::{CallService, ClipCache, ExternalEngine};
use async_trait::async_trait;
use axum::http::{Method, header};
use domain::{
    AudioStream, Chunks, ContentLanguage, EngineInfo, OneChunk, SpeechError, SpeechStream,
    SpeechSynthesizer, SpeechTranscriber, SynthesizedClip, TranscribeError, TranscriptEvent,
    TranscriptStream, Transcription, Voice,
};
use futures_util::{SinkExt, StreamExt};
use infrastructure::{
    FsClipStore, SqliteCallRepository, SqliteClipRepository, SqliteLessonRepository,
    SqliteTopicRepository, SqliteTtsUsage, UuidV7Generator,
};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::handshake::client::Request;
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

use super::harness::Harness;
use super::{Step, TOKEN};

/// What the fake engine hears in every utterance.
pub const HEARD: &str = "che cos'è un borrow?";
/// How long a test waits for a frame before failing.
const PATIENCE: Duration = Duration::from_secs(10);

struct Transcriber;

#[async_trait]
impl SpeechTranscriber for Transcriber {
    async fn transcribe_stream(
        &self,
        _audio: AudioStream,
        _language: Option<&str>,
    ) -> Result<TranscriptStream, TranscribeError> {
        Ok(OneChunk::boxed(Ok(TranscriptEvent::Final(Transcription {
            text: HEARD.to_owned(),
            language: None,
        }))))
    }
}

/// Speaks a sentence as a "clip" holding its own text.
struct Synthesizer(EngineInfo);

#[async_trait]
impl SpeechSynthesizer for Synthesizer {
    fn engine(&self) -> &EngineInfo {
        &self.0
    }
    fn voices(&self) -> Arc<[Voice]> {
        Arc::from([Voice {
            id: "remote".into(),
            label: "Remote".into(),
        }])
    }
    fn default_voice(&self) -> String {
        "remote".into()
    }
    async fn synthesize_stream(
        &self,
        mut text: Box<dyn Chunks<String>>,
        _voice: &str,
        _language: ContentLanguage,
    ) -> Result<SpeechStream, SpeechError> {
        let text = text.next().await.unwrap_or_default();
        Ok(OneChunk::boxed(Ok(SynthesizedClip {
            audio: text.into_bytes(),
            duration_ms: 700,
        })))
    }
}

/// Turns calls on in `h`.
pub fn with_calls(h: &mut Harness) {
    let engine = |name: &str| {
        Arc::new(Synthesizer(EngineInfo {
            engine: name.into(),
            model: "m".into(),
            params: String::new(),
        }))
    };
    let speech = Arc::new(
        ClipCache::new(
            engine("local"),
            Arc::new(SqliteClipRepository::new(h.pool.clone())),
            Arc::new(FsClipStore::new(
                std::env::temp_dir().join("teach_me_calls_unused"),
            )),
            h.state.clock.clone(),
            Arc::new(UuidV7Generator),
        )
        .with_external(
            ExternalEngine {
                synthesizer: engine("remote"),
                usage: Arc::new(SqliteTtsUsage::new(h.pool.clone())),
                monthly_chars: 10_000,
            },
            true,
        ),
    );
    let service = CallService::new(
        Arc::new(SqliteCallRepository::new(h.pool.clone())),
        Arc::new(SqliteLessonRepository::new(h.pool.clone())),
        Arc::new(SqliteTopicRepository::new(h.pool.clone())),
        h.state.keys.clone(),
        speech.clone(),
        Arc::new(UuidV7Generator),
        h.state.clock.clone(),
        120,
    );
    h.state = h
        .state
        .clone()
        .with_voice_calls(Arc::new(service), Arc::new(Transcriber), speech);
    h.router = build_router(h.state.clone(), Limits::default());
}

/// A lesson of `owner` to call about; its id.
pub async fn seed_lesson(h: &Harness) -> &'static str {
    const LESSON: &str = "01933b4e-0000-7000-8000-00000000a001";
    let folder = h.folder(TOKEN, "Lavoro").await;
    let topic = h.topic(TOKEN, &folder, "Rust").await;
    h.sql(
        "INSERT INTO lessons (id, topic_id, number, title, objective, estimated_minutes, catalog_version, \
         mission_version, document, plan, generation_job_id, created_at) \
         VALUES (?, ?, 1, 'Lezione', 'o', 5, 1, 1, '{}', '{}', 'gj1', '2026-11-08T14:00:00.000Z')",
        &[LESSON, &topic],
    )
    .await;
    LESSON
}

/// Starts a call over HTTP; its id.
pub async fn start_call(h: &Harness, lesson: &str) -> String {
    let path = format!("/api/v1/lessons/{lesson}/call");
    let res = h.request(Some(TOKEN), Method::POST, &path, None).await;
    assert!(res.status.is_success(), "{}", res.body);
    res.body["call_id"].as_str().unwrap().to_owned()
}

/// Serves the router of `h` on a local port; the base URL.
pub async fn serve(h: &Harness) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = h.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("ws://{address}")
}

pub struct Client(WebSocketStream<MaybeTlsStream<TcpStream>>);

/// A frame as the app sees it.
#[derive(Debug, PartialEq)]
pub enum Frame {
    Event(Value),
    Audio(Vec<u8>),
    Closed,
}

/// The error code in the body of a refused connection.
pub async fn refusal_code(base: &str, call: &str) -> String {
    let request = request(base, call, Some(TOKEN));
    match connect_async(request).await {
        Err(Error::Http(response)) => {
            let body = response.into_body().unwrap_or_default();
            let body: Value = serde_json::from_slice(&body).unwrap();
            body["error"]["code"].as_str().unwrap().to_owned()
        }
        other => panic!("not refused: {}", other.is_ok()),
    }
}

fn request(base: &str, call: &str, token: Option<&str>) -> Request {
    let mut request = format!("{base}/api/v1/calls/{call}/ws")
        .into_client_request()
        .unwrap();
    if let Some(token) = token {
        let value = format!("Bearer {token}").parse().unwrap();
        request.headers_mut().insert(header::AUTHORIZATION, value);
    }
    request
}

/// Opens the connection of a call; the status of a refusal.
pub async fn connect(base: &str, call: &str, token: Option<&str>) -> Result<Client, u16> {
    match connect_async(request(base, call, token)).await {
        Ok((socket, _)) => Ok(Client(socket)),
        Err(Error::Http(response)) => Err(response.status().as_u16()),
        Err(other) => panic!("cannot connect: {other}"),
    }
}

impl Client {
    pub async fn next(&mut self) -> Frame {
        loop {
            let message = timeout(PATIENCE, self.0.next()).await.expect("no frame");
            return match message {
                Some(Ok(Message::Text(text))) => Frame::Event(serde_json::from_str(&text).unwrap()),
                Some(Ok(Message::Binary(audio))) => Frame::Audio(audio.into()),
                Some(Ok(Message::Close(_))) | None => Frame::Closed,
                Some(Ok(_)) => continue,
                Some(Err(error)) => panic!("broken connection: {error}"),
            };
        }
    }

    pub async fn event(&mut self) -> Value {
        match self.next().await {
            Frame::Event(event) => event,
            other => panic!("expected an event, got {other:?}"),
        }
    }

    /// One sentence of teacher speech: its header, then its audio.
    pub async fn sentence(&mut self, turn: u32, seq: u32, text: &str) {
        assert_eq!(
            self.event().await,
            json!({"type": "teacher_audio", "turn": turn, "seq": seq, "duration_ms": 700})
        );
        assert_eq!(self.next().await, Frame::Audio(text.as_bytes().to_vec()));
    }

    pub async fn turn_end(&mut self, turn: u32) {
        assert_eq!(
            self.event().await,
            json!({"type": "turn_end", "turn": turn})
        );
    }

    pub async fn send(&mut self, event: Value) {
        let message = Message::Text(event.to_string().into());
        self.0.send(message).await.unwrap();
    }

    /// Reads, which also answers the pings, for `long`; nothing but pings may
    /// come.
    pub async fn stay(&mut self, long: Duration) {
        let until = tokio::time::Instant::now() + long;
        while let Ok(message) = tokio::time::timeout_at(until, self.0.next()).await {
            assert!(matches!(message, Some(Ok(Message::Ping(_)))), "{message:?}");
        }
    }

    pub async fn utterance(&mut self) {
        let message = Message::Binary(vec![0; 3200].into());
        self.0.send(message).await.unwrap();
    }

    /// Hangs up without a goodbye and reads what is left.
    pub async fn close(mut self) {
        self.0.close(None).await.unwrap();
        while let Ok(Some(Ok(_))) = timeout(PATIENCE, self.0.next()).await {}
    }
}

/// The script of a reply that only speaks.
pub fn says(text: &'static str) -> Vec<Step> {
    vec![Step::Delta(text)]
}
