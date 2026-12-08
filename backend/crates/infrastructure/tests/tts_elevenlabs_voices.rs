//! `ElevenLabs` voice list against a fake server on 127.0.0.1: nothing is ever paid.

use std::sync::{Arc, Mutex};

use domain::Secret;
use infrastructure::{
    ElevenLabsVoiceListConfig, ElevenLabsVoiceListError, ElevenLabsVoiceLister, MAX_VOICES,
};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const KEY: &str = "xi-test-key-123";

#[derive(Debug, Clone)]
struct Captured {
    request_line: String,
    key: Option<String>,
}

struct Fake {
    base_url: String,
    seen: Arc<Mutex<Vec<Captured>>>,
}

/// Answers the requests in order with (status, body); the last one repeats.
async fn fake(answers: Vec<(u16, String)>) -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut raw = Vec::new();
            let mut buf = [0u8; 4096];
            while !raw.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = socket.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&buf[..n]);
            }
            let head = String::from_utf8_lossy(&raw).to_string();
            let key = head.lines().find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.eq_ignore_ascii_case("xi-api-key")
                    .then(|| v.trim().to_owned())
            });
            let index = {
                let mut log = log.lock().unwrap();
                log.push(Captured {
                    request_line: head.lines().next().unwrap().to_owned(),
                    key,
                });
                log.len() - 1
            };
            let (status, body) = &answers[index.min(answers.len() - 1)];
            let reply = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(reply.as_bytes()).await.unwrap();
            let _ = socket.shutdown().await;
        }
    });
    Fake { base_url, seen }
}

fn lister(base_url: &str) -> ElevenLabsVoiceLister {
    let mut config = ElevenLabsVoiceListConfig::new(Secret::new(KEY).unwrap());
    base_url.clone_into(&mut config.base_url);
    ElevenLabsVoiceLister::new(&config).unwrap()
}

fn page(voices: &[Value], next: Option<&str>) -> (u16, String) {
    let body = match next {
        Some(t) => json!({"voices": voices, "has_more": true, "next_page_token": t}),
        None => json!({"voices": voices, "has_more": false, "next_page_token": null}),
    };
    (200, body.to_string())
}

fn verified(id: &str, name: &str, lang: &str) -> Value {
    json!({"voice_id": id, "name": name, "verified_languages": [{"language": lang}]})
}

fn labelled(id: &str, name: &str, lang: &str) -> Value {
    json!({"voice_id": id, "name": name, "labels": {"language": lang}})
}

fn ids(voices: &[domain::Voice]) -> Vec<&str> {
    voices.iter().map(|v| v.id.as_str()).collect()
}

#[tokio::test]
async fn request_carries_key_and_paging_parameters() {
    let server = fake(vec![page(&[], None)]).await;
    let voices = lister(&server.base_url).list_italian().await.unwrap();
    assert_eq!(voices.len(), 0);
    let seen = server.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].key.as_deref(), Some(KEY));
    let line = &seen[0].request_line;
    assert!(line.starts_with("GET /v2/voices?"), "{line}");
    assert!(line.contains("page_size=100"), "{line}");
    assert!(line.contains("include_total_count=false"), "{line}");
    assert!(!line.contains("next_page_token"), "{line}");
}

#[tokio::test]
async fn follows_next_page_token_until_the_last_page() {
    let server = fake(vec![
        page(&[verified("aaa", "Anna", "it")], Some("tok/1+x")),
        page(&[verified("bbb", "Bruno", "it")], None),
    ])
    .await;
    let voices = lister(&server.base_url).list_italian().await.unwrap();
    assert_eq!(ids(&voices), ["elevenlabs.aaa", "elevenlabs.bbb"]);
    let seen = server.seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    // The token is percent-encoded, not pasted raw into the query.
    assert!(
        seen[1].request_line.contains("next_page_token=tok%2F1%2Bx"),
        "{}",
        seen[1].request_line
    );
}

#[tokio::test]
async fn stops_after_ten_pages() {
    let server = fake(vec![page(&[], Some("again"))]).await;
    lister(&server.base_url).list_italian().await.unwrap();
    assert_eq!(server.seen.lock().unwrap().len(), 10);
}

#[tokio::test]
async fn keeps_only_italian_voices() {
    let server = fake(vec![page(
        &[
            verified("v1", "Verified", "it"),
            verified("v2", "Verified other", "en"),
            labelled("v3", "Label it", "IT"),
            labelled("v4", "Label italian", " Italian "),
            labelled("v5", "Label english", "english"),
            json!({"voice_id": "v6", "name": "Bare"}),
            json!({"voice_id": "v7", "name": "Nulls", "verified_languages": null, "labels": null}),
            json!({"voice_id": "v8", "name": "Extra", "unknown": 1,
                   "verified_languages": [{"language": "it", "model_id": "x"}]}),
        ],
        None,
    )])
    .await;
    let voices = lister(&server.base_url).list_italian().await.unwrap();
    assert_eq!(
        ids(&voices),
        [
            "elevenlabs.v8",
            "elevenlabs.v3",
            "elevenlabs.v4",
            "elevenlabs.v1"
        ]
    );
}

#[tokio::test]
async fn sorts_by_label_then_id_and_caps_the_list() {
    let mut all: Vec<Value> = (0..30)
        .map(|i| verified(&format!("id{i:02}"), &format!("Voice {:02}", i / 2), "it"))
        .collect();
    all.reverse();
    let server = fake(vec![page(&all, None)]).await;
    let voices = lister(&server.base_url).list_italian().await.unwrap();
    assert_eq!(voices.len(), MAX_VOICES);
    assert_eq!(voices[0].id, "elevenlabs.id00");
    assert_eq!(voices[1].id, "elevenlabs.id01");
    assert_eq!(voices[0].label, "Voice 00");
    assert_eq!(voices[19].id, "elevenlabs.id19");
    assert!(
        voices
            .windows(2)
            .all(|w| (&w[0].label, &w[0].id) <= (&w[1].label, &w[1].id))
    );
}

#[tokio::test]
async fn trims_and_cuts_long_names() {
    let long = format!("  {}  ", "é".repeat(60));
    let server = fake(vec![page(&[verified("v1", &long, "it")], None)]).await;
    let voices = lister(&server.base_url).list_italian().await.unwrap();
    assert_eq!(voices[0].label, "é".repeat(40));
}

#[tokio::test]
async fn skips_voices_that_cannot_be_offered() {
    let server = fake(vec![page(
        &[
            verified("ok1", "Fine", "it"),
            verified("ok2", "   ", "it"),
            json!({"voice_id": "ok3", "verified_languages": [{"language": "it"}]}),
            verified("bad/id", "Slash", "it"),
            verified("has space", "Space", "it"),
            verified("", "Empty id", "it"),
            verified(&"x".repeat(30), "Too long id", "it"),
            verified(&"y".repeat(29), "Longest id", "it"),
        ],
        None,
    )])
    .await;
    let voices = lister(&server.base_url).list_italian().await.unwrap();
    // "elevenlabs." is 11 characters: 29 more make exactly 40.
    let longest = format!("elevenlabs.{}", "y".repeat(29));
    // Sorted by label: "Fine" before "Longest id".
    assert_eq!(ids(&voices), ["elevenlabs.ok1", longest.as_str()]);
}

#[tokio::test]
async fn unauthorized_is_a_typed_error() {
    let server = fake(vec![(401, r#"{"detail":"secret body"}"#.to_owned())]).await;
    let err = lister(&server.base_url).list_italian().await.unwrap_err();
    assert!(
        matches!(err, ElevenLabsVoiceListError::Status(401)),
        "{err}"
    );
    assert!(!err.to_string().contains("secret body"));
}

#[tokio::test]
async fn rate_limit_on_a_later_page_fails_the_whole_listing() {
    let server = fake(vec![
        page(&[verified("aaa", "Anna", "it")], Some("t")),
        (429, "{}".to_owned()),
    ])
    .await;
    let err = lister(&server.base_url).list_italian().await.unwrap_err();
    assert!(
        matches!(err, ElevenLabsVoiceListError::Status(429)),
        "{err}"
    );
}

#[tokio::test]
async fn malformed_json_is_a_typed_error() {
    let server = fake(vec![(200, "not json".to_owned())]).await;
    let err = lister(&server.base_url).list_italian().await.unwrap_err();
    assert!(
        matches!(err, ElevenLabsVoiceListError::BadResponse),
        "{err}"
    );
}

#[tokio::test]
async fn unreachable_server_is_a_network_error() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let err = lister(&base).list_italian().await.unwrap_err();
    assert!(matches!(err, ElevenLabsVoiceListError::Network(_)), "{err}");
}

#[test]
fn rejects_a_bad_url_and_a_bad_key() {
    let mut config = ElevenLabsVoiceListConfig::new(Secret::new(KEY).unwrap());
    config.base_url = "ftp://x".to_owned();
    assert!(matches!(
        ElevenLabsVoiceLister::new(&config),
        Err(ElevenLabsVoiceListError::InvalidUrl)
    ));
    let config = ElevenLabsVoiceListConfig::new(Secret::verbatim("bad\nkey").unwrap());
    assert!(matches!(
        ElevenLabsVoiceLister::new(&config),
        Err(ElevenLabsVoiceListError::InvalidKey)
    ));
}
