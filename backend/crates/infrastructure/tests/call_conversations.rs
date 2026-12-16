//! `ElevenLabs` conversations adapter against a fake server on 127.0.0.1.

use std::sync::{Arc, Mutex};

use domain::Secret;
use domain::{CallConversations, ConversationDuration};
use infrastructure::{ElevenLabsConversations, ElevenLabsConversationsConfig};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Debug, Clone)]
struct Captured {
    request_line: String,
    key: Option<String>,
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
                let key = head.lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("xi-api-key")
                        .then(|| v.trim().to_owned())
                });
                log.lock().unwrap().push(Captured {
                    key,
                    request_line: head.lines().next().unwrap().to_owned(),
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

fn adapter(url: &str) -> ElevenLabsConversations {
    let mut c = ElevenLabsConversationsConfig::new(Secret::new(KEY).unwrap());
    url.clone_into(&mut c.base_url);
    ElevenLabsConversations::new(&c).unwrap()
}

#[tokio::test]
async fn a_finished_conversation_gives_its_duration() {
    for status in ["done", "processing"] {
        let fake = fake_engine(
            200,
            &format!(r#"{{"status":"{status}","metadata":{{"call_duration_secs":734,"x":1}},"transcript":[]}}"#),
        )
        .await;
        let got = adapter(&fake.base_url)
            .duration("conv_abc123")
            .await
            .unwrap();
        assert_eq!(got, ConversationDuration::Ended(734), "{status}");
        let seen = fake.seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 1);
        assert_eq!(
            seen[0].request_line,
            "GET /v1/convai/conversations/conv_abc123 HTTP/1.1"
        );
        assert_eq!(seen[0].key.as_deref(), Some(KEY));
    }
}

#[tokio::test]
async fn a_conversation_not_over_or_failed_gives_no_duration() {
    for status in ["initiated", "in-progress", "failed"] {
        let fake = fake_engine(
            200,
            &format!(r#"{{"status":"{status}","metadata":{{"call_duration_secs":12}}}}"#),
        )
        .await;
        assert!(
            adapter(&fake.base_url).duration("c").await.is_err(),
            "{status}"
        );
    }
}

#[tokio::test]
async fn a_404_means_the_conversation_does_not_exist() {
    let fake = fake_engine(404, r#"{"detail":{"status":"not_found"}}"#).await;
    let got = adapter(&fake.base_url).duration("conv_x").await.unwrap();
    assert_eq!(got, ConversationDuration::NotFound);
}

#[tokio::test]
async fn other_failures_and_unusable_bodies_are_errors() {
    for (status, body) in [
        (500, "{}"),
        (401, "{}"),
        (200, "not json"),
        (200, r#"{"status":"done"}"#),
        (
            200,
            r#"{"status":"done","metadata":{"call_duration_secs":null}}"#,
        ),
    ] {
        let fake = fake_engine(status, body).await;
        assert!(
            adapter(&fake.base_url).duration("c").await.is_err(),
            "{status} {body}"
        );
    }
}

#[tokio::test]
async fn an_unreachable_service_is_an_error() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    assert!(adapter(&url).duration("c").await.is_err());
}

#[tokio::test]
async fn the_id_is_one_path_segment() {
    let fake = fake_engine(404, "{}").await;
    let a = adapter(&fake.base_url);
    a.duration("a/b?x=1 #z").await.unwrap();
    // Dot segments are no ids: the service is not even asked.
    assert_eq!(
        a.duration("..").await.unwrap(),
        ConversationDuration::NotFound
    );
    let seen = fake.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(
        seen[0].request_line,
        "GET /v1/convai/conversations/a%2Fb%3Fx=1%20%23z HTTP/1.1"
    );
}
