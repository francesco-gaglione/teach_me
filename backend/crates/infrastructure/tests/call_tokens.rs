//! `ElevenLabs` call token adapter against a fake server on 127.0.0.1.

use std::sync::{Arc, Mutex};

use domain::CallTokens;
use domain::Secret;
use infrastructure::{ElevenLabsCallTokens, ElevenLabsCallTokensConfig};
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

fn adapter(url: &str) -> ElevenLabsCallTokens {
    let mut c = ElevenLabsCallTokensConfig::new("agent_42".to_owned(), Secret::new(KEY).unwrap());
    url.clone_into(&mut c.base_url);
    ElevenLabsCallTokens::new(&c).unwrap()
}

#[tokio::test]
async fn a_token_comes_with_its_conversation_id() {
    let fake = fake_engine(200, r#"{"token":"tok-secret","conversation_id":"conv_1"}"#).await;
    let got = adapter(&fake.base_url).issue().await.unwrap();
    assert_eq!(got.token, "tok-secret");
    assert_eq!(got.conversation_id.as_deref(), Some("conv_1"));
    let seen = fake.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!(
        seen[0].request_line,
        "GET /v1/convai/conversation/token?agent_id=agent_42 HTTP/1.1"
    );
    assert_eq!(seen[0].key.as_deref(), Some(KEY));
}

#[tokio::test]
async fn a_token_without_conversation_id_is_still_issued() {
    for body in [
        r#"{"token":"t"}"#,
        r#"{"token":"t","conversation_id":null}"#,
        r#"{"token":"t","conversation_id":""}"#,
    ] {
        let fake = fake_engine(200, body).await;
        let got = adapter(&fake.base_url).issue().await.unwrap();
        assert_eq!(got.token, "t", "{body}");
        assert_eq!(got.conversation_id, None, "{body}");
    }
}

#[tokio::test]
async fn a_non_2xx_is_an_error() {
    for status in [401, 404, 422, 500] {
        let fake = fake_engine(status, r#"{"detail":"nope"}"#).await;
        assert!(adapter(&fake.base_url).issue().await.is_err(), "{status}");
        let seen = fake.seen.lock().unwrap().clone();
        assert_eq!(seen[0].key.as_deref(), Some(KEY));
        assert!(seen[0].request_line.contains("agent_id=agent_42"));
    }
}

#[tokio::test]
async fn a_missing_or_empty_token_is_an_error() {
    for body in [
        r"{}",
        r#"{"token":null}"#,
        r#"{"token":""}"#,
        r#"{"conversation_id":"c"}"#,
        "not json",
    ] {
        let fake = fake_engine(200, body).await;
        assert!(adapter(&fake.base_url).issue().await.is_err(), "{body}");
    }
}

#[tokio::test]
async fn an_unreachable_service_is_an_error() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    assert!(adapter(&url).issue().await.is_err());
}

#[tokio::test]
async fn the_agent_id_is_one_query_value() {
    let fake = fake_engine(200, r#"{"token":"t"}"#).await;
    let mut c = ElevenLabsCallTokensConfig::new("a&b=1 #z".to_owned(), Secret::new(KEY).unwrap());
    c.base_url.clone_from(&fake.base_url);
    ElevenLabsCallTokens::new(&c)
        .unwrap()
        .issue()
        .await
        .unwrap();
    let seen = fake.seen.lock().unwrap().clone();
    assert_eq!(
        seen[0].request_line,
        "GET /v1/convai/conversation/token?agent_id=a%26b%3D1+%23z HTTP/1.1"
    );
}
