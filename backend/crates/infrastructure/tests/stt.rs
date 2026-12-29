//! OpenAI-compatible STT adapter against a fake engine on 127.0.0.1.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use domain::{
    AudioEncoding, AudioStream, OneChunk, SpeechTranscriber, TranscribeError, TranscriptEvent,
};
use infrastructure::{OpenAiSttConfig, OpenAiSttTranscriber};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Debug, Clone)]
struct Captured {
    request_line: String,
    content_type: Option<String>,
    body: Vec<u8>,
}

struct Fake {
    base_url: String,
    seen: Arc<Mutex<Vec<Captured>>>,
}

/// Answers every request with `status` and `body`.
async fn fake_engine(status: u16, body: &str) -> Fake {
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
                log.lock().unwrap().push(Captured {
                    request_line: head.lines().next().unwrap().to_owned(),
                    content_type,
                    body: raw[head_end..head_end + length].to_vec(),
                });
                let reply = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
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

fn adapter(url: &str) -> OpenAiSttTranscriber {
    OpenAiSttTranscriber::new(OpenAiSttConfig::new(url)).unwrap()
}

const WAV: &[u8] = b"RIFF\x24\0\0\0WAVEfmt AUDIO-BYTES";

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|w| w == needle.as_bytes())
}

#[tokio::test]
async fn it_posts_a_multipart_form_and_reads_text_and_language() {
    let fake = fake_engine(
        200,
        r#"{"text":" Ripassiamo le schede \n","language":"it","duration":3.2,"segments":[]}"#,
    )
    .await;
    let heard = adapter(&fake.base_url).transcribe(WAV, None).await.unwrap();
    assert_eq!(heard.text, "Ripassiamo le schede");
    assert_eq!(heard.language.as_deref(), Some("it"));

    let seen = fake.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(
        seen[0].request_line,
        "POST /v1/audio/transcriptions HTTP/1.1"
    );
    assert!(
        seen[0]
            .content_type
            .as_deref()
            .is_some_and(|c| c.starts_with("multipart/form-data; boundary="))
    );
    let body = &seen[0].body;
    assert!(contains(body, "name=\"file\""));
    assert!(contains(body, "AUDIO-BYTES"));
    assert!(contains(body, "name=\"model\""));
    assert!(contains(body, OpenAiSttConfig::DEFAULT_MODEL));
    assert!(contains(body, "name=\"response_format\""));
    assert!(contains(body, "verbose_json"));
    assert!(
        !contains(body, "name=\"language\""),
        "detection is automatic"
    );
}

#[tokio::test]
async fn a_requested_language_is_sent_and_a_plain_json_answer_has_none() {
    let fake = fake_engine(200, r#"{"text":"hello"}"#).await;
    let heard = adapter(&fake.base_url)
        .transcribe(WAV, Some("en"))
        .await
        .unwrap();
    assert_eq!(heard.text, "hello");
    assert_eq!(heard.language, None);
    let body = fake.seen.lock().unwrap()[0].body.clone();
    assert!(contains(&body, "name=\"language\""));
}

#[tokio::test]
async fn a_language_name_instead_of_a_code_is_not_passed_on() {
    let fake = fake_engine(200, r#"{"text":"ciao","language":"italian"}"#).await;
    let heard = adapter(&fake.base_url).transcribe(WAV, None).await.unwrap();
    assert_eq!(heard.language, None);
}

#[tokio::test]
async fn engine_errors_are_told_apart() {
    for (status, unavailable) in [
        (502, true),
        (503, true),
        (504, true),
        (400, false),
        (404, false),
        (500, false),
    ] {
        let fake = fake_engine(status, r#"{"detail":"secret words"}"#).await;
        let err = adapter(&fake.base_url)
            .transcribe(WAV, None)
            .await
            .unwrap_err();
        assert_eq!(
            matches!(err, TranscribeError::Unavailable(_)),
            unavailable,
            "{status}"
        );
        assert!(
            !err.to_string().contains("secret"),
            "the engine body is not echoed"
        );
    }
}

#[tokio::test]
async fn an_answer_that_is_not_json_fails() {
    let fake = fake_engine(200, "just text").await;
    assert!(matches!(
        adapter(&fake.base_url).transcribe(WAV, None).await,
        Err(TranscribeError::Failed(_))
    ));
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

    // An engine that accepts and never answers.
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", silent.local_addr().unwrap());
    let mut config = OpenAiSttConfig::new(url);
    config.request_timeout = Duration::from_millis(200);
    let a = OpenAiSttTranscriber::new(config).unwrap();
    assert!(matches!(
        a.transcribe(WAV, None).await,
        Err(TranscribeError::Unavailable(_))
    ));
}

#[tokio::test]
async fn the_probe_asks_health() {
    let fake = fake_engine(200, "{}").await;
    assert!(adapter(&fake.base_url).is_up().await);
    assert_eq!(
        fake.seen.lock().unwrap()[0].request_line,
        "GET /health HTTP/1.1"
    );
    let fake = fake_engine(500, "{}").await;
    assert!(!adapter(&fake.base_url).is_up().await);
}

#[tokio::test]
async fn pcm_chunks_are_sent_as_one_wav_and_the_text_comes_out_as_a_stream() {
    let fake = fake_engine(200, r#"{"text":"hello","language":"en"}"#).await;
    let audio = AudioStream {
        encoding: AudioEncoding::Pcm16kMono,
        chunks: OneChunk::boxed(b"PCM-SAMPLES!".to_vec()),
    };

    let mut heard = adapter(&fake.base_url)
        .transcribe_stream(audio, None)
        .await
        .unwrap();

    let TranscriptEvent::Final(segment) = heard.next().await.unwrap().unwrap() else {
        panic!("a whole answer is a final segment");
    };
    assert_eq!(segment.text, "hello");
    assert!(heard.next().await.is_none());
    let seen = fake.seen.lock().unwrap();
    assert!(contains(&seen[0].body, "WAVEfmt "));
    assert!(contains(&seen[0].body, "PCM-SAMPLES!"));
}
