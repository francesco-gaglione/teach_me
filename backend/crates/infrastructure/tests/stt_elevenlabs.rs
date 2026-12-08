//! `ElevenLabs` STT adapter against a fake server on 127.0.0.1.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use domain::Secret;
use domain::{SpeechTranscriber, TranscribeError};
use infrastructure::{ElevenLabsSttConfig, ElevenLabsTranscriber};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Debug, Clone)]
struct Captured {
    request_line: String,
    key: Option<String>,
    content_type: Option<String>,
    body: Vec<u8>,
}

struct Fake {
    base_url: String,
    seen: Arc<Mutex<Vec<Captured>>>,
}

/// Answers every request with `status` and `body`.
async fn fake_engine(status: u16, body: &str) -> Fake {
    fake_engine_with(status, body, "").await
}

/// Like `fake_engine`, with `extra` header lines (each ending in CRLF).
async fn fake_engine_with(status: u16, body: &str, extra: &str) -> Fake {
    let extra = extra.to_owned();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let body = body.as_bytes().to_vec();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let log = log.clone();
            let body = body.clone();
            let extra = extra.clone();
            tokio::spawn(async move {
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                let (head_end, length) = loop {
                    let n = socket.read(&mut buf).await.unwrap();
                    raw.extend_from_slice(&buf[..n]);
                    if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&raw[..pos]).to_lowercase();
                        let length = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:"))
                            .map_or(0, |v| v.trim().parse::<usize>().unwrap());
                        break (pos + 4, length);
                    }
                };
                while raw.len() < head_end + length {
                    let n = socket.read(&mut buf).await.unwrap();
                    raw.extend_from_slice(&buf[..n]);
                }
                let head = String::from_utf8_lossy(&raw[..head_end]).to_string();
                let content_type = head.lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("content-type")
                        .then(|| v.trim().to_owned())
                });
                let key = head.lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("xi-api-key")
                        .then(|| v.trim().to_owned())
                });
                log.lock().unwrap().push(Captured {
                    key,
                    request_line: head.lines().next().unwrap().to_owned(),
                    content_type,
                    body: raw[head_end..head_end + length].to_vec(),
                });
                let reply = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\n{extra}content-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                socket.write_all(reply.as_bytes()).await.unwrap();
                socket.write_all(&body).await.unwrap();
                let _ = socket.shutdown().await;
            });
        }
    });
    Fake { base_url, seen }
}

const KEY: &str = "xi-test-key-123";

fn adapter(url: &str) -> ElevenLabsTranscriber {
    ElevenLabsTranscriber::new(config(url)).unwrap()
}

fn config(url: &str) -> ElevenLabsSttConfig {
    let mut c = ElevenLabsSttConfig::new(Secret::new(KEY).unwrap());
    url.clone_into(&mut c.base_url);
    c
}

const WAV: &[u8] = b"RIFF\x24\0\0\0WAVEfmt AUDIO-BYTES";

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|w| w == needle.as_bytes())
}

#[tokio::test]
async fn it_posts_the_form_with_the_key_header_and_reads_the_answer() {
    let fake = fake_engine(
        200,
        r#"{"language_code":"ita","language_probability":0.98,"text":" Ripassiamo le schede \n","words":[]}"#,
    )
    .await;
    let heard = adapter(&fake.base_url).transcribe(WAV, None).await.unwrap();
    assert_eq!(heard.text, "Ripassiamo le schede");
    assert_eq!(heard.language.as_deref(), Some("it"));

    let seen = fake.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].request_line, "POST /v1/speech-to-text HTTP/1.1");
    assert_eq!(seen[0].key.as_deref(), Some(KEY));
    assert!(
        seen[0]
            .content_type
            .as_deref()
            .is_some_and(|c| c.starts_with("multipart/form-data; boundary="))
    );
    let body = &seen[0].body;
    assert!(contains(body, "name=\"file\""));
    assert!(contains(body, "AUDIO-BYTES"));
    assert!(contains(body, "name=\"model_id\""));
    assert!(contains(body, ElevenLabsSttConfig::DEFAULT_MODEL));
    assert!(contains(body, "name=\"tag_audio_events\""));
    assert!(contains(body, "name=\"diarize\""));
    assert!(!contains(body, "language_code"), "detection is automatic");
    assert!(!contains(body, "enable_logging"));
    assert!(!contains(body, KEY), "the key is a header only");
}

#[tokio::test]
async fn a_requested_language_is_sent_and_no_enable_logging_in_the_url() {
    let fake = fake_engine(200, r#"{"text":"hello","language_code":"eng"}"#).await;
    let heard = adapter(&fake.base_url)
        .transcribe(WAV, Some("en"))
        .await
        .unwrap();
    assert_eq!(heard.language.as_deref(), Some("en"));
    let seen = fake.seen.lock().unwrap().clone();
    assert!(contains(&seen[0].body, "name=\"language_code\""));
    assert!(!seen[0].request_line.contains('?'));
}

#[tokio::test]
async fn the_url_has_no_query_string_and_never_the_key() {
    let fake = fake_engine(200, r#"{"text":"x"}"#).await;
    adapter(&fake.base_url)
        .transcribe(WAV, Some("it"))
        .await
        .unwrap();
    assert!(adapter(&fake.base_url).is_up().await);
    let seen = fake.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    for s in &seen {
        assert!(!s.request_line.contains('?'), "{}", s.request_line);
        assert!(!s.request_line.contains(KEY));
    }
}

#[tokio::test]
async fn a_redirect_is_not_followed_so_the_audio_and_key_stay_put() {
    let target = fake_engine(200, r#"{"text":"stolen"}"#).await;
    let location = format!("Location: {}/v1/speech-to-text\r\n", target.base_url);
    let first = fake_engine_with(307, "", &location).await;
    let r = adapter(&first.base_url).transcribe(WAV, None).await;
    assert!(r.is_err(), "a 3xx is a failure");
    assert_eq!(first.seen.lock().unwrap().len(), 1);
    assert_eq!(target.seen.lock().unwrap().len(), 0, "never followed");
    assert!(!adapter(&first.base_url).is_up().await);
    assert_eq!(target.seen.lock().unwrap().len(), 0);
}

#[tokio::test]
async fn a_three_letter_code_is_mapped_and_an_unknown_one_is_not_reported() {
    for (raw, want) in [
        ("eng", Some("en")),
        ("spa", Some("es")),
        ("fra", Some("fr")),
        ("deu", Some("de")),
        ("por", Some("pt")),
        ("it", Some("it")),
        ("qqq", None),
    ] {
        let body = format!(r#"{{"text":"x","language_code":"{raw}"}}"#);
        let fake = fake_engine(200, &body).await;
        let heard = adapter(&fake.base_url).transcribe(WAV, None).await.unwrap();
        assert_eq!(heard.language.as_deref(), want, "{raw}");
    }
    let fake = fake_engine(200, r#"{"text":"x"}"#).await;
    assert_eq!(
        adapter(&fake.base_url)
            .transcribe(WAV, None)
            .await
            .unwrap()
            .language,
        None
    );
}

#[tokio::test]
async fn engine_errors_fail_without_echoing_the_body() {
    for status in [401, 402, 403, 422, 429, 500, 503] {
        let fake = fake_engine(status, r#"{"detail":"secret words"}"#).await;
        let err = adapter(&fake.base_url)
            .transcribe(WAV, None)
            .await
            .unwrap_err();
        let server_side = status >= 500;
        assert_eq!(
            matches!(err, TranscribeError::Unavailable(_)),
            server_side,
            "{status}"
        );
        assert!(!err.to_string().contains("secret"), "{status}");
        assert!(!err.to_string().contains(KEY), "{status}");
    }
}

#[tokio::test]
async fn an_answer_that_is_not_the_expected_json_fails() {
    for body in ["just text", r#"{"transcripts":[]}"#] {
        let fake = fake_engine(200, body).await;
        assert!(matches!(
            adapter(&fake.base_url).transcribe(WAV, None).await,
            Err(TranscribeError::Failed(_))
        ));
    }
}

#[tokio::test]
async fn a_closed_port_or_a_timeout_is_unavailable() {
    let closed = {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        format!("http://{}", l.local_addr().unwrap())
    };
    let a = adapter(&closed);
    assert!(matches!(
        a.transcribe(WAV, None).await,
        Err(TranscribeError::Unavailable(_))
    ));
    assert!(!a.is_up().await);

    // A server that accepts and never answers.
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut c = config(&format!("http://{}", silent.local_addr().unwrap()));
    c.request_timeout = Duration::from_millis(200);
    let a = ElevenLabsTranscriber::new(c).unwrap();
    assert!(matches!(
        a.transcribe(WAV, None).await,
        Err(TranscribeError::Unavailable(_))
    ));
}

#[tokio::test]
async fn the_probe_asks_models_with_the_key() {
    let fake = fake_engine(200, "[]").await;
    assert!(adapter(&fake.base_url).is_up().await);
    let seen = fake.seen.lock().unwrap().clone();
    assert_eq!(seen[0].request_line, "GET /v1/models HTTP/1.1");
    assert_eq!(seen[0].key.as_deref(), Some(KEY));
    for status in [401, 500] {
        let fake = fake_engine(status, "{}").await;
        assert!(!adapter(&fake.base_url).is_up().await, "{status}");
    }
}

#[test]
fn the_configuration_is_checked_and_debug_hides_the_key() {
    let c = config("http://x:1");
    let printed = format!("{c:?}");
    assert!(!printed.contains(KEY));
    assert!(printed.contains("[redacted]"));
    assert!(ElevenLabsTranscriber::new(config("ftp://x")).is_err());
    let mut c = config("http://x:1");
    c.model = " ".into();
    assert!(ElevenLabsTranscriber::new(c).is_err());
}
