//! `ElevenLabs` TTS adapter against a fake server on 127.0.0.1: nothing is ever paid.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use domain::{ContentLanguage, Secret, SpeechError, SpeechSynthesizer, Voice};
use infrastructure::{ElevenLabsSynthesizer, ElevenLabsTtsConfig};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Debug, Clone)]
struct Captured {
    request_line: String,
    content_type: Option<String>,
    key: Option<String>,
    body: Value,
}

struct Fake {
    base_url: String,
    seen: Arc<Mutex<Vec<Captured>>>,
}

/// Answers every request with `status` and `body`.
async fn fake_engine(status: u16, content_type: &str, body: Vec<u8>) -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let content_type = content_type.to_owned();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let log = log.clone();
            let content_type = content_type.clone();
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
                let header = |name: &str| {
                    head.lines().find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case(name).then(|| v.trim().to_owned())
                    })
                };
                log.lock().unwrap().push(Captured {
                    key: header("xi-api-key"),
                    request_line: head.lines().next().unwrap().to_owned(),
                    content_type: header("content-type"),
                    body: serde_json::from_slice(&raw[head_end..head_end + length])
                        .unwrap_or(Value::Null),
                });
                let reply = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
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

fn voices() -> Vec<Voice> {
    vec![
        Voice {
            id: "elevenlabs.VoiceAaa111".into(),
            label: "Alfa".into(),
        },
        Voice {
            id: "elevenlabs.VoiceBbb222".into(),
            label: "Beta".into(),
        },
    ]
}

fn config(base_url: &str) -> ElevenLabsTtsConfig {
    let mut c = ElevenLabsTtsConfig::new(
        Secret::new(KEY).unwrap(),
        voices(),
        "elevenlabs.VoiceAaa111",
    );
    base_url.clone_into(&mut c.base_url);
    c.request_timeout = Duration::from_secs(10);
    c
}

fn synthesizer(base_url: &str) -> ElevenLabsSynthesizer {
    ElevenLabsSynthesizer::new(config(base_url)).unwrap()
}

/// Raw 16-bit little-endian PCM, as `pcm_24000` delivers it.
fn pcm(samples: &[i16]) -> Vec<u8> {
    samples.iter().flat_map(|s| s.to_le_bytes()).collect()
}

fn second_of_tone() -> Vec<u8> {
    pcm(&(0..24_000i16)
        .map(|i| (i % 100) * 200 - 10_000)
        .collect::<Vec<_>>())
}

#[tokio::test]
async fn sends_the_documented_request_and_returns_ogg_opus() {
    let fake = fake_engine(200, "application/octet-stream", second_of_tone()).await;
    let tts = synthesizer(&fake.base_url);

    let clip = tts
        .synthesize(
            "Ciao a tutti.",
            "elevenlabs.VoiceBbb222",
            ContentLanguage::It,
        )
        .await
        .unwrap();

    assert!(clip.audio.starts_with(b"OggS"));
    assert!(clip.audio.windows(8).any(|w| w == b"OpusHead"));
    assert_eq!(clip.duration_ms, 1000);
    let seen = fake.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(
        seen[0].request_line,
        "POST /v1/text-to-speech/VoiceBbb222?output_format=pcm_24000 HTTP/1.1"
    );
    assert_eq!(seen[0].key.as_deref(), Some(KEY));
    assert_eq!(seen[0].content_type.as_deref(), Some("application/json"));
    // multilingual_v2 takes no language_code: it must not be sent.
    assert_eq!(
        seen[0].body,
        json!({
            "text": "Ciao a tutti.",
            "model_id": "eleven_multilingual_v2",
            "seed": 42,
            "voice_settings": {
                "stability": 0.5, "similarity_boost": 0.75, "style": 0.0,
                "speed": 1.0, "use_speaker_boost": true
            }
        })
    );
    assert!(!seen[0].body.to_string().contains(KEY));
}

#[tokio::test]
async fn a_model_that_takes_a_language_gets_the_iso_code() {
    let fake = fake_engine(200, "audio/pcm", second_of_tone()).await;
    let mut c = config(&fake.base_url);
    c.model = "eleven_flash_v2_5".into();
    let tts = ElevenLabsSynthesizer::new(c).unwrap();

    tts.synthesize("Hello.", "elevenlabs.VoiceAaa111", ContentLanguage::En)
        .await
        .unwrap();

    let seen = fake.seen.lock().unwrap();
    assert_eq!(seen[0].body["language_code"], "en");
    assert_eq!(seen[0].body["model_id"], "eleven_flash_v2_5");
}

#[tokio::test]
async fn an_unlisted_voice_never_reaches_the_engine() {
    let fake = fake_engine(200, "audio/pcm", second_of_tone()).await;
    let tts = synthesizer(&fake.base_url);
    for id in [
        "ghost",
        "VoiceAaa111",
        "elevenlabs.Other",
        "elevenlabs.../x",
    ] {
        let err = tts
            .synthesize("t", id, ContentLanguage::It)
            .await
            .unwrap_err();
        assert!(matches!(err, SpeechError::UnknownVoice), "{id}");
    }
    assert!(fake.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn rate_limits_and_server_errors_are_unavailable() {
    for status in [401u16, 429, 500, 502, 503] {
        let fake = fake_engine(status, "application/json", b"{}".to_vec()).await;
        let err = synthesizer(&fake.base_url)
            .synthesize("t", "elevenlabs.VoiceAaa111", ContentLanguage::It)
            .await
            .unwrap_err();
        assert!(
            matches!(err, SpeechError::Unavailable(_)),
            "{status}: {err:?}"
        );
    }
}

#[tokio::test]
async fn a_402_refuses_the_voice_and_remove_voice_drops_only_it() {
    let fake = fake_engine(402, "application/json", b"{}".to_vec()).await;
    let s = synthesizer(&fake.base_url);
    let err = s
        .synthesize("t", "elevenlabs.VoiceAaa111", ContentLanguage::It)
        .await
        .unwrap_err();
    assert!(matches!(err, SpeechError::VoiceNotAllowed(_)), "{err:?}");
    let before = s.voices().len();
    s.remove_voice("elevenlabs.VoiceAaa111");
    assert_eq!(s.voices().len(), before - 1);
    assert!(s.voices().iter().all(|v| v.id != "elevenlabs.VoiceAaa111"));
}

#[tokio::test]
async fn other_client_errors_are_failures_and_the_body_is_not_echoed() {
    for status in [400u16, 404, 422] {
        let body = br#"{"detail":{"message":"SECRET-ENGINE-TEXT"}}"#.to_vec();
        let fake = fake_engine(status, "application/json", body).await;
        let err = synthesizer(&fake.base_url)
            .synthesize("t", "elevenlabs.VoiceAaa111", ContentLanguage::It)
            .await
            .unwrap_err();
        match &err {
            SpeechError::Failed(m) => {
                assert!(m.contains(&status.to_string()), "{m}");
                assert!(!m.contains("SECRET-ENGINE-TEXT") && !m.contains(KEY), "{m}");
            }
            other => panic!("{status}: {other:?}"),
        }
    }
}

#[tokio::test]
async fn a_timeout_and_nobody_listening_are_unavailable() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((socket, _)) = listener.accept().await {
            held.push(socket);
        }
    });
    let mut c = config(&base_url);
    c.request_timeout = Duration::from_millis(300);
    let err = ElevenLabsSynthesizer::new(c)
        .unwrap()
        .synthesize("t", "elevenlabs.VoiceAaa111", ContentLanguage::It)
        .await
        .unwrap_err();
    assert!(matches!(err, SpeechError::Unavailable(_)), "{err:?}");

    let err = synthesizer("http://127.0.0.1:1")
        .synthesize("t", "elevenlabs.VoiceAaa111", ContentLanguage::It)
        .await
        .unwrap_err();
    assert!(matches!(err, SpeechError::Unavailable(_)), "{err:?}");
}

#[tokio::test]
async fn a_redirect_is_not_followed() {
    let target = fake_engine(200, "audio/pcm", second_of_tone()).await;
    let redirect = fake_engine(307, "text/plain", Vec::new()).await;
    // The fake answers 307 without a Location: reqwest cannot follow it, and
    // with redirects off the status is the answer either way.
    let err = synthesizer(&redirect.base_url)
        .synthesize("t", "elevenlabs.VoiceAaa111", ContentLanguage::It)
        .await
        .unwrap_err();
    assert!(matches!(err, SpeechError::Failed(_)), "{err:?}");
    assert!(target.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn unusable_audio_is_a_failure() {
    for body in [Vec::new(), vec![1u8, 2, 3]] {
        let fake = fake_engine(200, "audio/pcm", body).await;
        let err = synthesizer(&fake.base_url)
            .synthesize("t", "elevenlabs.VoiceAaa111", ContentLanguage::It)
            .await
            .unwrap_err();
        assert!(matches!(err, SpeechError::Failed(_)), "{err:?}");
    }
}

#[tokio::test]
async fn the_probe_asks_models_with_the_key() {
    let fake = fake_engine(200, "application/json", b"[]".to_vec()).await;
    assert!(synthesizer(&fake.base_url).is_up().await);
    {
        let seen = fake.seen.lock().unwrap();
        assert_eq!(seen[0].request_line, "GET /v1/models HTTP/1.1");
        assert_eq!(seen[0].key.as_deref(), Some(KEY));
    }
    let down = fake_engine(401, "application/json", b"{}".to_vec()).await;
    assert!(!synthesizer(&down.base_url).is_up().await);
    assert!(!synthesizer("http://127.0.0.1:1").is_up().await);
}

#[tokio::test]
async fn the_engine_identity_covers_model_format_and_settings() {
    let tts = synthesizer("http://127.0.0.1:1");
    let info = tts.engine();
    assert_eq!(info.engine, "elevenlabs");
    assert_eq!(info.model, "eleven_multilingual_v2");
    for part in [
        "pcm_24000",
        "seed=42",
        "stability=0.5",
        "speed=1",
        "ogg-opus-mono",
    ] {
        assert!(info.params.contains(part), "{part} in {}", info.params);
    }
    let mut c = config("http://127.0.0.1:1");
    c.voice_settings.stability = 0.9;
    assert_ne!(
        ElevenLabsSynthesizer::new(c).unwrap().engine().params,
        info.params
    );
    assert_eq!(tts.default_voice(), "elevenlabs.VoiceAaa111");
    assert_eq!(tts.voices().len(), 2);
}

#[test]
fn the_list_can_start_empty_and_be_replaced_at_runtime() {
    let mut c = config("http://127.0.0.1:1");
    c.voices.clear();
    c.default_voice = "elevenlabs.VoiceBbb222".into();
    let tts = ElevenLabsSynthesizer::new(c).expect("an empty list is allowed");
    assert!(tts.voices().is_empty());

    tts.set_voices(voices());
    assert_eq!(tts.voices().len(), 2);
    // The configured default counts while it is listed.
    assert_eq!(tts.default_voice(), "elevenlabs.VoiceBbb222");

    // Else the first voice is the default; invalid and repeated ids are dropped.
    let mut list = voices();
    list.remove(1);
    list.push(Voice {
        id: "elevenlabs.a/b".into(),
        label: "Bad".into(),
    });
    list.push(list[0].clone());
    tts.set_voices(list);
    assert_eq!(tts.voices().len(), 1);
    assert_eq!(tts.default_voice(), "elevenlabs.VoiceAaa111");

    tts.set_voices(vec![]);
    assert_eq!(tts.default_voice(), "");
}

#[tokio::test]
async fn a_voice_that_left_the_list_is_refused() {
    let tts = ElevenLabsSynthesizer::new(config("http://127.0.0.1:1")).unwrap();
    tts.set_voices(vec![]);
    let err = tts
        .synthesize("Ciao.", "elevenlabs.VoiceAaa111", ContentLanguage::It)
        .await
        .unwrap_err();
    assert!(matches!(err, SpeechError::UnknownVoice), "{err:?}");
}

#[test]
fn the_configuration_is_checked_and_nothing_prints_the_key() {
    let ok = config("https://api.elevenlabs.io");
    assert!(ok.validate().is_ok());
    assert!(!format!("{ok:?}").contains(KEY));
    assert!(
        !format!(
            "{:?}",
            ElevenLabsTtsConfig::new(Secret::new(KEY).unwrap(), voices(), "x")
        )
        .contains(KEY)
    );

    let bad = |f: &dyn Fn(&mut ElevenLabsTtsConfig)| {
        let mut c = ok.clone();
        f(&mut c);
        let err = ElevenLabsSynthesizer::new(c)
            .err()
            .expect("must be refused");
        assert!(!format!("{err} {err:?}").contains(KEY));
        err.to_string()
    };
    bad(&|c| c.base_url = "ftp://x".into());
    bad(&|c| c.model = " ".into());
    bad(&|c| c.voices[0].id = "VoiceAaa111".into());
    bad(&|c| c.voices[0].id = "elevenlabs.a/b".into());
    bad(&|c| c.voices[1].id = c.voices[0].id.clone());
    bad(&|c| c.voices[0].label = "x".repeat(41));
    let _ = bad(&|c| c.api_key = Secret::new("bad\nkey").unwrap());
}
