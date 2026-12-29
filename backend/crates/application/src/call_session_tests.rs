use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use domain::{
    Chunks, Clock, EngineInfo, SpeechStream, SpeechSynthesizer, TranscriptEvent, TranscriptStream,
    Transcription, TtsUsage, Voice, join_text, usage_month,
};
use serde_json::json;
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tokio::time::timeout;

use super::*;
use crate::audio::ExternalEngine;
use crate::audio::tests::MemClips;
use crate::audio_queue::tests::{Env, env_external};
use crate::fakes::{FakeLlm, SeqIds, Step};

/// What the transcriber does with one utterance.
enum Hear {
    Text(&'static str),
    Fail,
    Hang,
    /// Answers once released.
    Gated(Arc<Notify>, &'static str),
}

#[derive(Default)]
struct FakeStt {
    script: Mutex<VecDeque<Hear>>,
    /// The audio received, as the engine would get it (WAV).
    received: Mutex<Vec<Vec<u8>>>,
}

#[async_trait]
impl SpeechTranscriber for FakeStt {
    async fn transcribe_stream(
        &self,
        audio: AudioStream,
        _language: Option<&str>,
    ) -> Result<TranscriptStream, TranscribeError> {
        let wav = audio.into_wav().await;
        self.received.lock().unwrap().push(wav);
        let next = self.script.lock().unwrap().pop_front();
        let text = match next {
            Some(Hear::Text(text)) => text,
            Some(Hear::Fail) => return Err(TranscribeError::Unavailable("down".into())),
            Some(Hear::Hang) => std::future::pending().await,
            Some(Hear::Gated(gate, text)) => {
                gate.notified().await;
                text
            }
            None => "",
        };
        Ok(OneChunk::boxed(Ok(TranscriptEvent::Final(Transcription {
            text: text.to_owned(),
            language: None,
        }))))
    }
}

/// The remote engine (voices `x1`, `x2`). The audio of a clip is
/// `voice:text`.
struct FakeRemote {
    info: EngineInfo,
    voices: Mutex<Arc<[Voice]>>,
    /// The errors of the next requests; `None` succeeds, as does the rest.
    script: Mutex<VecDeque<Option<SpeechError>>>,
    requests: Mutex<Vec<String>>,
    /// Holds every answer until released.
    gate: Mutex<Option<Arc<Notify>>>,
}

impl Default for FakeRemote {
    fn default() -> Self {
        Self {
            info: EngineInfo {
                engine: "fake".into(),
                model: "m".into(),
                params: String::new(),
            },
            voices: Mutex::new(
                ["x1", "x2"]
                    .map(|id| Voice {
                        id: id.into(),
                        label: id.into(),
                    })
                    .into(),
            ),
            script: Mutex::default(),
            requests: Mutex::default(),
            gate: Mutex::default(),
        }
    }
}

#[async_trait]
impl SpeechSynthesizer for FakeRemote {
    fn engine(&self) -> &EngineInfo {
        &self.info
    }
    fn voices(&self) -> Arc<[Voice]> {
        self.voices.lock().unwrap().clone()
    }
    fn default_voice(&self) -> String {
        self.voices()
            .first()
            .map_or_else(String::new, |v| v.id.clone())
    }
    fn remove_voice(&self, voice: &str) {
        let mut voices = self.voices.lock().unwrap();
        *voices = voices.iter().filter(|v| v.id != voice).cloned().collect();
    }
    async fn synthesize_stream(
        &self,
        text: Box<dyn Chunks<String>>,
        voice: &str,
        _language: ContentLanguage,
    ) -> Result<SpeechStream, SpeechError> {
        let spoken = format!("{voice}:{}", join_text(text).await);
        self.requests.lock().unwrap().push(spoken.clone());
        let gate = self.gate.lock().unwrap().clone();
        if let Some(gate) = gate {
            gate.notified().await;
        }
        if let Some(Some(error)) = self.script.lock().unwrap().pop_front() {
            return Err(error);
        }
        Ok(OneChunk::boxed(Ok(SynthesizedClip {
            audio: spoken.into_bytes(),
            duration_ms: 1000,
        })))
    }
}

struct Call {
    env: Env,
    llm: Arc<FakeLlm>,
    stt: Arc<FakeStt>,
    tts: Arc<FakeRemote>,
    speech: Arc<ClipCache>,
    app: mpsc::Sender<CallInput>,
    events: mpsc::Receiver<CallOutput>,
    state: watch::Receiver<CallState>,
    session: JoinHandle<Result<CallClosure, CallSessionError>>,
}

#[derive(Default)]
struct Given<'a> {
    cap: Option<u64>,
    saved_voice: Option<&'a str>,
    replies: Vec<Vec<Step>>,
    heard: Vec<Hear>,
    speech: Vec<Option<SpeechError>>,
    speech_gate: Option<Arc<Notify>>,
}

fn call(given: Given<'_>) -> Call {
    let env = env_external(1000, false);
    let tts = Arc::new(FakeRemote::default());
    tts.script.lock().unwrap().extend(given.speech);
    *tts.gate.lock().unwrap() = given.speech_gate;
    let speech = Arc::new(
        ClipCache::new(
            env.tts.clone(),
            Arc::new(MemClips::default()),
            env.store.clone(),
            env.clock.clone(),
            Arc::new(SeqIds::default()),
        )
        .with_external(
            ExternalEngine {
                synthesizer: tts.clone(),
                usage: env.usage.clone(),
                monthly_chars: given.cap.unwrap_or(1000),
            },
            false,
        ),
    );
    let llm = FakeLlm::with(given.replies);
    let stt = Arc::new(FakeStt::default());
    stt.script.lock().unwrap().extend(given.heard);
    let session = CallSession::new(
        CallPorts {
            llm: llm.clone(),
            stt: stt.clone(),
            speech: speech.clone(),
        },
        CallSetup {
            user: UserId::OWNER,
            llm_key: Secret::new("sk-test").unwrap(),
            prompt: "teach".into(),
            language: ContentLanguage::It,
            saved_voice: given.saved_voice.map(str::to_owned),
        },
    );
    let state = session.state();
    let (app, inbound) = mpsc::channel(8);
    let (outbound, events) = mpsc::channel(8);
    Call {
        env,
        llm,
        stt,
        tts,
        speech,
        app,
        events,
        state,
        session: tokio::spawn(session.run(inbound, outbound)),
    }
}

impl Call {
    async fn event(&mut self) -> CallOutput {
        // Longer than the session's own timeouts, for the paused-clock tests.
        timeout(Duration::from_secs(60), self.events.recv())
            .await
            .expect("no event in time")
            .expect("the session stopped")
    }

    /// The speech of one sentence, as `(turn, seq, spoken)`.
    async fn sentence(&mut self) -> (u32, u32, String) {
        match self.event().await {
            CallOutput::TeacherAudio {
                turn, seq, audio, ..
            } => (turn, seq, String::from_utf8(audio).unwrap()),
            other => panic!("expected speech, got {other:?}"),
        }
    }

    async fn turn_end(&mut self, turn: u32) {
        assert_eq!(self.event().await, CallOutput::TurnEnd { turn });
    }

    async fn turn_failed(&mut self, turn: u32) {
        assert_eq!(self.event().await, CallOutput::TurnFailed { turn });
        self.turn_end(turn).await;
    }

    async fn send(&self, input: CallInput) {
        self.app.send(input).await.unwrap();
    }

    async fn say(&self) {
        self.send(CallInput::Utterance(vec![1, 0])).await;
    }

    /// Plays the opening turn of one sentence.
    async fn open(&mut self) {
        self.sentence().await;
        self.turn_end(1).await;
        self.send(CallInput::PlaybackFinished { turn: 1 }).await;
    }

    fn requests(&self) -> Vec<LlmRequest> {
        self.llm.requests.lock().unwrap().clone()
    }

    async fn asked(&self, times: usize) {
        while self.requests().len() < times {
            tokio::task::yield_now().await;
        }
    }

    /// Hangs up and checks that nothing else was said.
    async fn hang_up(mut self) {
        self.send(CallInput::End).await;
        assert_eq!(
            self.event().await,
            CallOutput::End {
                reason: CallEndReason::App
            }
        );
        assert_eq!(
            self.session.await.unwrap().unwrap(),
            CallClosure::Ended(CallEndReason::App)
        );
        assert_eq!(*self.state.borrow(), CallState::Ended);
    }

    /// The call ends by itself, in error.
    async fn failed(mut self) -> CallSessionError {
        assert_eq!(
            self.event().await,
            CallOutput::End {
                reason: CallEndReason::Error
            }
        );
        self.session.await.unwrap().unwrap_err()
    }

    async fn chars_used(&self) -> u64 {
        let month = usage_month(self.env.clock.now());
        self.env.usage.chars_used(&month).await.unwrap()
    }
}

fn reply(text: &'static str) -> Vec<Step> {
    vec![Step::Delta(text)]
}

fn llm_fails() -> Vec<Step> {
    vec![Step::Err(LlmError::Unavailable)]
}

fn down() -> SpeechError {
    SpeechError::Unavailable("down".into())
}

fn texts(message: &LlmMessage) -> Vec<&str> {
    message
        .parts
        .iter()
        .filter_map(|p| match p {
            Part::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect()
}

fn history(request: &LlmRequest) -> Vec<(MessageRole, Vec<&str>)> {
    request
        .messages
        .iter()
        .map(|m| (m.role, texts(m)))
        .collect()
}

#[tokio::test]
async fn the_teacher_opens_the_call_without_learner_input() {
    let mut c = call(Given {
        saved_voice: Some("x2"),
        replies: vec![reply("Ciao! Cominciamo.")],
        ..Given::default()
    });
    assert_eq!(c.sentence().await, (1, 1, "x2:Ciao!".into()));
    assert_eq!(c.sentence().await, (1, 2, "x2:Cominciamo.".into()));
    c.turn_end(1).await;
    assert_eq!(*c.state.borrow(), CallState::Speaking);
    let request = c.requests()[0].clone();
    assert_eq!(request.system[0].text, "teach");
    assert_eq!(request.api_key, Secret::new("sk-test"));
    assert_eq!(texts(&request.messages[0]), ["[call_started]"]);
    assert!(request.system[0].cache_breakpoint && request.messages[0].cache_breakpoint);
    assert!(c.stt.received.lock().unwrap().is_empty());
    c.hang_up().await;
}

#[tokio::test]
async fn a_learner_turn_is_transcribed_answered_and_spoken() {
    let mut c = call(Given {
        replies: vec![reply("Ciao."), reply("Vale 3.14, circa. Capito?")],
        heard: vec![Hear::Text(" Quanto vale pi greco? ")],
        ..Given::default()
    });
    c.sentence().await;
    c.turn_end(1).await;
    // Speech over the teacher is dropped: not even transcribed.
    c.send(CallInput::Utterance(vec![9, 9])).await;
    c.send(CallInput::PlaybackFinished { turn: 1 }).await;
    c.say().await;
    assert_eq!(c.sentence().await, (2, 1, "x1:Vale 3.14, circa.".into()));
    assert_eq!(c.sentence().await, (2, 2, "x1:Capito?".into()));
    c.turn_end(2).await;
    let received = c.stt.received.lock().unwrap().clone();
    assert_eq!(received.len(), 1);
    assert_eq!(received[0][44..], [1, 0]);
    assert_eq!(
        history(&c.requests()[1]),
        [
            (MessageRole::User, vec!["[call_started]"]),
            (MessageRole::Assistant, vec!["Ciao."]),
            (MessageRole::User, vec!["Quanto vale pi greco?"]),
        ]
    );
    c.hang_up().await;
}

#[tokio::test]
async fn the_first_sentence_is_sent_before_the_reply_ends() {
    let gate = Arc::new(Notify::new());
    let script = vec![
        Step::Delta("Prima frase. Sec"),
        Step::Wait(gate.clone()),
        Step::Delta("onda."),
    ];
    let mut c = call(Given {
        replies: vec![script],
        ..Given::default()
    });
    assert_eq!(c.sentence().await, (1, 1, "x1:Prima frase.".into()));
    assert!(c.events.try_recv().is_err());
    gate.notify_one();
    assert_eq!(c.sentence().await, (1, 2, "x1:Seconda.".into()));
    c.turn_end(1).await;
    c.hang_up().await;
}

#[tokio::test]
async fn speech_goes_on_past_the_monthly_cap_and_is_counted() {
    let mut c = call(Given {
        cap: Some(3),
        replies: vec![reply("Uno. Due.")],
        ..Given::default()
    });
    assert_eq!(c.sentence().await.2, "x1:Uno.");
    assert_eq!(c.sentence().await.2, "x1:Due.");
    c.turn_end(1).await;
    assert_eq!(c.chars_used().await, 8);
    assert!(c.speech.cap_reached().await.unwrap());
    c.hang_up().await;
}

#[tokio::test]
async fn a_sentence_is_counted_even_if_the_call_hangs_up_while_it_is_made() {
    let gate = Arc::new(Notify::new());
    let c = call(Given {
        replies: vec![reply("Uno.")],
        speech_gate: Some(gate.clone()),
        ..Given::default()
    });
    while c.tts.requests.lock().unwrap().is_empty() {
        tokio::task::yield_now().await;
    }
    let (usage, clock) = (c.env.usage.clone(), c.env.clock.clone());
    c.hang_up().await;
    gate.notify_one();
    let month = usage_month(clock.now());
    timeout(Duration::from_secs(5), async {
        while usage.chars_used(&month).await.unwrap() != 4 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("not counted");
}

#[tokio::test]
async fn a_saved_local_voice_gives_way_to_the_remote_default() {
    let mut c = call(Given {
        saved_voice: Some("a"),
        replies: vec![reply("Ciao.")],
        ..Given::default()
    });
    assert_eq!(c.sentence().await.2, "x1:Ciao.");
    c.turn_end(1).await;
    c.hang_up().await;
}

#[tokio::test]
async fn an_utterance_with_no_words_gets_a_turn_with_no_audio() {
    let mut c = call(Given {
        replies: vec![reply("Ciao."), reply("Si.")],
        heard: vec![Hear::Text("  "), Hear::Text("eccomi")],
        ..Given::default()
    });
    c.open().await;
    // Too short or too long to be audio: not even transcribed.
    c.send(CallInput::Utterance(vec![0])).await;
    c.turn_end(2).await;
    c.send(CallInput::Utterance(vec![0; MAX_UTTERANCE_BYTES + 2]))
        .await;
    c.turn_end(3).await;
    assert!(c.stt.received.lock().unwrap().is_empty());
    c.say().await;
    c.turn_end(4).await;
    assert_eq!(c.requests().len(), 1);
    assert_eq!(*c.state.borrow(), CallState::Listening);
    c.say().await;
    assert_eq!(c.sentence().await, (5, 1, "x1:Si.".into()));
    c.turn_end(5).await;
    c.hang_up().await;
}

#[tokio::test]
async fn a_reply_with_nothing_to_say_is_an_ordinary_empty_turn() {
    let mut c = call(Given {
        replies: vec![reply("...")],
        ..Given::default()
    });
    c.turn_end(1).await;
    assert_eq!(*c.state.borrow(), CallState::Listening);
    assert!(c.tts.requests.lock().unwrap().is_empty());
    c.hang_up().await;
}

#[tokio::test]
async fn an_utterance_before_the_teacher_speaks_replaces_the_pending_reply() {
    let mut c = call(Given {
        replies: vec![
            reply("Ciao."),
            vec![Step::Wait(Arc::new(Notify::new()))],
            reply("Ecco."),
        ],
        heard: vec![Hear::Text("primo"), Hear::Text("secondo")],
        ..Given::default()
    });
    c.open().await;
    c.say().await;
    c.asked(2).await;
    c.say().await;
    assert_eq!(c.sentence().await, (2, 1, "x1:Ecco.".into()));
    c.turn_end(2).await;
    assert_eq!(texts(&c.requests()[2].messages[2]), ["primo", "secondo"]);
    c.hang_up().await;
}

#[tokio::test]
async fn an_utterance_during_transcription_joins_the_same_question() {
    let gate = Arc::new(Notify::new());
    let mut c = call(Given {
        replies: vec![reply("Ciao."), reply("Ecco.")],
        heard: vec![Hear::Gated(gate.clone(), "primo"), Hear::Text("secondo")],
        ..Given::default()
    });
    c.open().await;
    c.say().await;
    c.say().await;
    gate.notify_one();
    assert_eq!(c.sentence().await, (2, 1, "x1:Ecco.".into()));
    c.turn_end(2).await;
    assert_eq!(c.requests().len(), 2);
    assert_eq!(texts(&c.requests()[1].messages[2]), ["primo", "secondo"]);
    c.hang_up().await;
}

#[tokio::test]
async fn hanging_up_stops_a_reply_or_a_transcription_in_progress() {
    let script = vec![Step::Delta("Prima. "), Step::Wait(Arc::new(Notify::new()))];
    let mut c = call(Given {
        replies: vec![script],
        ..Given::default()
    });
    c.sentence().await;
    c.hang_up().await;

    let mut c = call(Given {
        replies: vec![reply("Ciao.")],
        heard: vec![Hear::Hang],
        ..Given::default()
    });
    c.open().await;
    c.say().await;
    c.hang_up().await;
}

#[tokio::test]
async fn a_lost_connection_closes_the_session() {
    // The app stops talking.
    let mut c = call(Given {
        replies: vec![reply("Ciao.")],
        ..Given::default()
    });
    c.open().await;
    drop(c.app);
    assert_eq!(c.session.await.unwrap().unwrap(), CallClosure::Disconnected);
    // The app stops listening.
    let c = call(Given {
        replies: vec![reply("Ciao.")],
        ..Given::default()
    });
    drop(c.events);
    assert_eq!(c.session.await.unwrap().unwrap(), CallClosure::Disconnected);
}

#[tokio::test]
async fn a_failed_transcription_costs_one_turn() {
    let mut c = call(Given {
        replies: vec![reply("Ciao."), reply("Si.")],
        heard: vec![Hear::Fail, Hear::Text("eccomi")],
        ..Given::default()
    });
    c.open().await;
    c.say().await;
    c.turn_failed(2).await;
    assert_eq!(*c.state.borrow(), CallState::Listening);
    c.say().await;
    assert_eq!(c.sentence().await, (3, 1, "x1:Si.".into()));
    c.turn_end(3).await;
    c.hang_up().await;
}

#[tokio::test(start_paused = true)]
async fn a_transcription_that_does_not_answer_times_out() {
    let mut c = call(Given {
        replies: vec![reply("Ciao.")],
        heard: vec![Hear::Hang],
        ..Given::default()
    });
    c.open().await;
    c.say().await;
    c.turn_failed(2).await;
    c.hang_up().await;
}

#[tokio::test]
async fn a_failed_sentence_is_retried_once_then_skipped() {
    let mut c = call(Given {
        replies: vec![reply("Uno. Due. Tre."), reply("Si.")],
        heard: vec![Hear::Text("eccomi")],
        speech: vec![Some(down()), None, Some(down()), Some(down())],
        ..Given::default()
    });
    assert_eq!(c.sentence().await, (1, 1, "x1:Uno.".into()));
    assert_eq!(c.sentence().await, (1, 2, "x1:Tre.".into()));
    c.turn_end(1).await;
    c.send(CallInput::PlaybackFinished { turn: 1 }).await;
    c.say().await;
    c.sentence().await;
    c.turn_end(2).await;
    assert_eq!(texts(&c.requests()[1].messages[1]), ["Uno. Tre."]);
    c.hang_up().await;
}

#[tokio::test]
async fn a_refused_voice_is_dropped_and_the_remote_default_takes_over() {
    let mut c = call(Given {
        saved_voice: Some("x2"),
        replies: vec![reply("Uno. Due.")],
        speech: vec![Some(SpeechError::VoiceNotAllowed("402".into()))],
        ..Given::default()
    });
    assert_eq!(c.sentence().await.2, "x1:Uno.");
    assert_eq!(c.sentence().await.2, "x1:Due.");
    c.turn_end(1).await;
    assert!(!c.speech.voices().iter().any(|v| v.id == "x2"));
    c.hang_up().await;
}

#[tokio::test]
async fn an_unknown_voice_is_replaced_by_the_remote_default() {
    let mut c = call(Given {
        saved_voice: Some("x2"),
        replies: vec![reply("Uno.")],
        speech: vec![Some(SpeechError::UnknownVoice)],
        ..Given::default()
    });
    assert_eq!(c.sentence().await.2, "x1:Uno.");
    c.turn_end(1).await;
    c.hang_up().await;
}

#[tokio::test]
async fn a_call_with_no_voice_left_ends() {
    let refused = || Some(SpeechError::VoiceNotAllowed("402".into()));
    // `x1` is refused, then `x2` on the retry; the second sentence finds it
    // refused again and no other voice.
    let c = call(Given {
        replies: vec![reply("Uno. Due.")],
        speech: vec![refused(), refused(), refused()],
        ..Given::default()
    });
    assert!(matches!(c.failed().await, CallSessionError::NoRemoteVoice));
}

#[tokio::test]
async fn a_model_failure_midway_keeps_only_what_was_spoken() {
    let script = vec![Step::Delta("Uno. Du"), Step::Err(LlmError::Unavailable)];
    let mut c = call(Given {
        replies: vec![script, reply("Si.")],
        heard: vec![Hear::Text("eccomi")],
        ..Given::default()
    });
    assert_eq!(c.sentence().await.2, "x1:Uno.");
    c.turn_end(1).await;
    c.send(CallInput::PlaybackFinished { turn: 1 }).await;
    c.say().await;
    c.sentence().await;
    c.turn_end(2).await;
    assert_eq!(texts(&c.requests()[1].messages[1]), ["Uno."]);
    c.hang_up().await;
}

#[tokio::test]
async fn a_failed_opening_is_retried_once() {
    let mut c = call(Given {
        replies: vec![llm_fails(), reply("Ciao.")],
        ..Given::default()
    });
    assert_eq!(c.sentence().await, (1, 1, "x1:Ciao.".into()));
    c.turn_end(1).await;
    c.hang_up().await;

    let mut c = call(Given {
        replies: vec![llm_fails(), llm_fails()],
        ..Given::default()
    });
    c.turn_failed(1).await;
    assert!(matches!(
        c.failed().await,
        CallSessionError::Llm(LlmError::Unavailable)
    ));
}

#[tokio::test]
async fn three_failed_turns_in_a_row_end_the_call() {
    let mut c = call(Given {
        replies: vec![
            reply("Ciao."),
            llm_fails(),
            llm_fails(),
            reply("Si."),
            llm_fails(),
            llm_fails(),
            llm_fails(),
        ],
        heard: (0..6).map(|_| Hear::Text("e poi?")).collect(),
        ..Given::default()
    });
    c.open().await;
    for turn in [2, 3] {
        c.say().await;
        c.turn_failed(turn).await;
    }
    // A turn that speaks starts the count again.
    c.say().await;
    c.sentence().await;
    c.turn_end(4).await;
    c.send(CallInput::PlaybackFinished { turn: 4 }).await;
    for turn in [5, 6, 7] {
        c.say().await;
        c.turn_failed(turn).await;
    }
    c.failed().await;
}

#[tokio::test]
async fn a_failure_no_retry_can_mend_ends_the_call_at_once() {
    for error in [
        LlmError::Authentication,
        LlmError::CreditExhausted,
        LlmError::ContextTooLong,
        LlmError::InvalidRequest("bad".into()),
    ] {
        let c = call(Given {
            replies: vec![vec![Step::Err(error.clone())]],
            ..Given::default()
        });
        assert!(matches!(c.failed().await, CallSessionError::Llm(e) if e == error));
    }
}

#[tokio::test]
async fn text_before_a_tool_call_is_spoken_when_the_tool_block_starts() {
    let gate = Arc::new(Notify::new());
    let script = vec![
        Step::Delta("Ecco un esempio"),
        Step::Event(LlmEvent::ToolCallStarted {
            block: 1,
            id: "t".into(),
            name: "show_block".into(),
        }),
        Step::Wait(gate.clone()),
        Step::Event(LlmEvent::TextDelta {
            block: 2,
            text: "Continuiamo.".into(),
        }),
    ];
    let mut c = call(Given {
        replies: vec![script, reply("Si.")],
        heard: vec![Hear::Text("eccomi")],
        ..Given::default()
    });
    assert_eq!(c.sentence().await, (1, 1, "x1:Ecco un esempio".into()));
    gate.notify_one();
    assert_eq!(c.sentence().await, (1, 2, "x1:Continuiamo.".into()));
    c.turn_end(1).await;
    c.send(CallInput::PlaybackFinished { turn: 1 }).await;
    c.say().await;
    c.sentence().await;
    c.turn_end(2).await;
    assert_eq!(
        texts(&c.requests()[1].messages[1]),
        ["Ecco un esempio", "Continuiamo."]
    );
    c.hang_up().await;
}

const PAUSED: &str = "paused, waiting: end your turn now";

/// A reply that says `text`, if any, and then calls the tools.
fn calling(text: Option<&'static str>, calls: &[(&'static str, &'static str, Value)]) -> Vec<Step> {
    let calls = calls.iter().map(|(id, name, input)| Step::Tool {
        id,
        name,
        input: input.clone(),
    });
    text.map(Step::Delta).into_iter().chain(calls).collect()
}

fn exercise(text: Option<&'static str>) -> Vec<Step> {
    calling(text, &[("e1", "start_exercise", json!({"block_id": "q"}))])
}

fn end_call(text: Option<&'static str>, reason: &str) -> Vec<Step> {
    calling(text, &[("x1", "end_call", json!({"reason": reason}))])
}

fn result(id: &str, content: &str) -> Part {
    Part::ToolResult {
        tool_use_id: id.to_owned(),
        content: content.to_owned(),
        is_error: false,
    }
}

impl Call {
    /// The next event, a call to `name`, and its id.
    async fn tool_call(&mut self, name: &str) -> String {
        match self.event().await {
            CallOutput::ToolCall { id, name: got, .. } if got == name => id,
            other => panic!("expected {name}, got {other:?}"),
        }
    }

    async fn answer(&self, id: &str, result: &str) {
        self.send(CallInput::ToolResult {
            id: id.to_owned(),
            result: result.to_owned(),
        })
        .await;
    }

    async fn app(&self, text: &str) {
        self.send(CallInput::AppMessage {
            text: text.to_owned(),
        })
        .await;
    }

    async fn played(&self, turn: u32) {
        self.send(CallInput::PlaybackFinished { turn }).await;
    }

    /// Lets the session take in all that was sent to it.
    async fn settle(&self) {
        for _ in 0..100 {
            tokio::task::yield_now().await;
        }
    }

    async fn ended(mut self, reason: CallEndReason) {
        assert_eq!(self.event().await, CallOutput::End { reason });
        assert_eq!(
            self.session.await.unwrap().unwrap(),
            CallClosure::Ended(reason)
        );
    }
}

#[tokio::test]
async fn a_tool_call_goes_to_the_app_and_its_result_to_the_model() {
    let thinking = json!({"type": "thinking", "signature": "s"});
    let mut first = vec![
        Step::Event(LlmEvent::ProviderBlock {
            block: 0,
            provider: "anthropic".into(),
            payload: thinking.clone(),
        }),
        Step::Event(LlmEvent::TextDelta {
            block: 0,
            text: "Guarda.".into(),
        }),
    ];
    first.extend(calling(
        None,
        &[("s1", "show_block", json!({"block_id": "p"}))],
    ));
    let mut c = call(Given {
        replies: vec![first, reply("Eccolo.")],
        ..Given::default()
    });
    assert_eq!(c.sentence().await, (1, 1, "x1:Guarda.".into()));
    assert_eq!(
        c.event().await,
        CallOutput::ToolCall {
            id: "s1".into(),
            name: "show_block".into(),
            arguments: json!({"block_id": "p"}),
        }
    );
    c.settle().await;
    assert_eq!(c.requests().len(), 1, "the result is awaited");
    c.answer("other", "ok").await;
    c.answer("s1", "ok").await;
    assert_eq!(c.sentence().await, (1, 2, "x1:Eccolo.".into()));
    c.turn_end(1).await;

    let requests = c.requests();
    let names: Vec<_> = requests[0]
        .tools
        .iter()
        .map(|t| match t {
            ToolDef::Function { name, .. } => name.as_str(),
            _ => panic!("not a function"),
        })
        .collect();
    assert_eq!(names, ["show_block", "start_exercise", "end_call"]);
    let messages = &requests[1].messages;
    assert_eq!(
        messages[1].parts,
        [
            Part::ProviderBlock {
                provider: "anthropic".into(),
                payload: thinking,
            },
            Part::Text("Guarda.".into()),
            Part::ToolUse {
                id: "s1".into(),
                name: "show_block".into(),
                input: json!({"block_id": "p"}),
            },
        ]
    );
    assert_eq!(messages[2].role, MessageRole::User);
    assert_eq!(messages[2].parts, [result("s1", "ok")]);
    c.hang_up().await;
}

#[tokio::test]
async fn app_messages_and_results_during_a_reply_are_queued() {
    let gate = Arc::new(Notify::new());
    let mut first = vec![Step::Delta("Uno. "), Step::Wait(gate.clone())];
    first.extend(calling(
        None,
        &[("s1", "show_block", json!({"block_id": "p"}))],
    ));
    let mut c = call(Given {
        replies: vec![first, reply("Due."), reply("Ci sei.")],
        ..Given::default()
    });
    c.sentence().await;
    c.app("[silence_check]").await;
    c.settle().await;
    gate.notify_one();
    let id = c.tool_call("show_block").await;
    c.app("[pause_check]").await;
    c.answer(&id, "ok").await;
    c.sentence().await;
    c.turn_end(1).await;
    // Answered next, both in one turn.
    assert_eq!(c.sentence().await, (2, 1, "x1:Ci sei.".into()));
    c.turn_end(2).await;
    let messages = c.requests()[2].messages.clone();
    assert_eq!(
        texts(messages.last().unwrap()),
        ["[silence_check]", "[pause_check]"]
    );
    c.hang_up().await;
}

#[tokio::test]
async fn a_paused_exercise_waits_for_the_app_or_the_learner() {
    let mut c = call(Given {
        replies: vec![
            exercise(Some("Ora tu.")),
            reply("Un indizio."),
            reply("Bravo."),
        ],
        heard: vec![Hear::Text("  "), Hear::Text("aiuto")],
        ..Given::default()
    });
    c.sentence().await;
    let id = c.tool_call("start_exercise").await;
    c.answer(&id, PAUSED).await;
    c.turn_end(1).await;
    assert_eq!(c.requests().len(), 1);
    assert_eq!(*c.state.borrow(), CallState::Paused);
    c.played(1).await;
    // No words, no reply.
    c.say().await;
    c.turn_end(2).await;
    assert_eq!(*c.state.borrow(), CallState::Paused);
    assert_eq!(c.requests().len(), 1);
    // A doubt is answered and the pause goes on.
    c.say().await;
    c.sentence().await;
    c.turn_end(3).await;
    c.played(3).await;
    c.settle().await;
    assert_eq!(*c.state.borrow(), CallState::Paused);
    let messages = c.requests()[1].messages.clone();
    assert_eq!(
        messages.last().unwrap().parts,
        [result("e1", PAUSED), Part::Text("aiuto".into())]
    );

    c.app("[exercise_result] block=q outcome=correct feedback=\"\"")
        .await;
    c.sentence().await;
    c.turn_end(4).await;
    c.played(4).await;
    c.settle().await;
    assert_eq!(*c.state.borrow(), CallState::Listening);
    c.hang_up().await;
}

#[tokio::test]
async fn an_exercise_that_does_not_pause_lets_the_teacher_go_on() {
    let mut c = call(Given {
        replies: vec![exercise(Some("Ora tu.")), reply("Avanti.")],
        ..Given::default()
    });
    c.sentence().await;
    let id = c.tool_call("start_exercise").await;
    c.answer(&id, "already_answered outcome=correct").await;
    assert_eq!(c.sentence().await, (1, 2, "x1:Avanti.".into()));
    c.turn_end(1).await;
    assert_eq!(*c.state.borrow(), CallState::Speaking);
    c.hang_up().await;
}

fn refused(id: &str) -> Part {
    Part::ToolResult {
        tool_use_id: id.to_owned(),
        content: SPEAK_FIRST.to_owned(),
        is_error: true,
    }
}

#[tokio::test]
async fn a_silent_exercise_start_is_refused_and_the_model_asked_again() {
    // Speech of an earlier turn does not count, and neither does text with
    // nothing to say.
    let mut c = call(Given {
        replies: vec![reply("Ciao."), exercise(Some("...")), reply("Riprova.")],
        ..Given::default()
    });
    c.open().await;
    c.app("[exercise_result] block=q outcome=wrong feedback=\"\"")
        .await;
    // The next event is speech: nothing was sent to the app.
    assert_eq!(c.sentence().await, (2, 1, "x1:Riprova.".into()));
    c.turn_end(2).await;
    assert_eq!(*c.state.borrow(), CallState::Speaking);
    let requests = c.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[2].messages.last().unwrap().parts, [refused("e1")]);
    c.played(2).await;
    c.settle().await;
    assert_eq!(*c.state.borrow(), CallState::Listening);
    c.hang_up().await;
}

#[tokio::test]
async fn an_exercise_started_after_speaking_is_sent_and_pauses() {
    let start = ("e2", "start_exercise", json!({"block_id": "q"}));
    // Speech in the same reply as the retry, or in an earlier round of it.
    let same_round = vec![calling(Some("Ora tu."), std::slice::from_ref(&start))];
    let earlier_round = vec![
        calling(
            Some("Ora tu."),
            &[("s1", "show_block", json!({"block_id": "p"}))],
        ),
        calling(None, std::slice::from_ref(&start)),
    ];
    for retry in [same_round, earlier_round] {
        let shows = retry.len() > 1;
        let mut c = call(Given {
            replies: std::iter::once(exercise(None)).chain(retry).collect(),
            ..Given::default()
        });
        assert_eq!(c.sentence().await, (1, 1, "x1:Ora tu.".into()));
        if shows {
            let id = c.tool_call("show_block").await;
            c.answer(&id, "ok").await;
        }
        assert_eq!(c.tool_call("start_exercise").await, "e2");
        c.answer("e2", PAUSED).await;
        c.turn_end(1).await;
        assert_eq!(*c.state.borrow(), CallState::Paused);
        assert_eq!(
            c.requests()[1].messages.last().unwrap().parts,
            [refused("e1")]
        );
        c.hang_up().await;
    }
}

#[tokio::test]
async fn text_after_the_exercise_call_in_the_same_reply_counts_as_speech() {
    let mut reply = exercise(None);
    reply.push(Step::Event(LlmEvent::TextDelta {
        block: 1,
        text: "Think about the price.".into(),
    }));
    let mut c = call(Given {
        replies: vec![reply],
        ..Given::default()
    });
    assert_eq!(c.sentence().await.2, "x1:Think about the price.");
    let id = c.tool_call("start_exercise").await;
    c.answer(&id, PAUSED).await;
    c.turn_end(1).await;
    assert_eq!(*c.state.borrow(), CallState::Paused);
    assert_eq!(c.requests().len(), 1);
    c.hang_up().await;
}

#[tokio::test]
async fn an_opening_where_only_a_refused_exercise_ran_fails_the_call() {
    let mut c = call(Given {
        replies: vec![exercise(None), llm_fails(), llm_fails()],
        ..Given::default()
    });
    c.turn_failed(1).await;
    assert!(matches!(
        c.failed().await,
        CallSessionError::Llm(LlmError::Unavailable)
    ));
}

#[tokio::test]
async fn silent_exercise_starts_count_toward_the_round_limit() {
    let mut replies: Vec<_> = (0..MAX_ROUNDS).map(|_| exercise(None)).collect();
    replies.push(exercise(Some("Eccomi.")));
    let mut c = call(Given {
        replies,
        ..Given::default()
    });
    assert_eq!(c.sentence().await, (1, 1, "x1:Eccomi.".into()));
    c.turn_end(1).await;
    let requests = c.requests();
    assert_eq!(requests.len(), MAX_ROUNDS as usize + 1);
    assert_eq!(requests.last().unwrap().tool_choice, ToolChoice::None);
    c.hang_up().await;
}

#[tokio::test]
async fn the_call_ends_once_the_goodbye_has_been_played() {
    for (reason, ends) in [
        ("lesson_finished", CallEndReason::Teacher),
        ("time_limit", CallEndReason::TimeLimit),
        ("whatever", CallEndReason::Teacher),
    ] {
        let mut c = call(Given {
            replies: vec![end_call(Some("Ciao."), reason)],
            ..Given::default()
        });
        c.sentence().await;
        let id = c.tool_call("end_call").await;
        c.answer(&id, "ok").await;
        c.turn_end(1).await;
        // What comes now is not answered.
        c.app("[silence_check]").await;
        c.say().await;
        c.settle().await;
        assert!(c.events.try_recv().is_err());
        assert_eq!(c.requests().len(), 1);
        c.played(1).await;
        c.ended(ends).await;
    }
}

#[tokio::test]
async fn a_goodbye_with_no_audio_ends_the_call_at_once() {
    let mut c = call(Given {
        replies: vec![end_call(None, "silence")],
        ..Given::default()
    });
    let id = c.tool_call("end_call").await;
    c.answer(&id, "ok").await;
    c.turn_end(1).await;
    c.ended(CallEndReason::Teacher).await;
}

#[tokio::test]
async fn an_exercise_is_refused_while_the_call_is_ending() {
    let mut c = call(Given {
        replies: vec![calling(
            Some("Ciao."),
            &[
                ("x1", "end_call", json!({"reason": "learner_request"})),
                ("e1", "start_exercise", json!({"block_id": "q"})),
            ],
        )],
        ..Given::default()
    });
    c.sentence().await;
    let id = c.tool_call("end_call").await;
    c.answer(&id, "ok").await;
    // Never sent to the app, so the turn just ends and nothing pauses.
    c.turn_end(1).await;
    assert_eq!(*c.state.borrow(), CallState::Speaking);
    c.played(1).await;
    c.ended(CallEndReason::Teacher).await;
}

#[tokio::test]
async fn a_refused_exercise_and_an_unknown_tool_are_answered_by_the_session() {
    let mut session = CallSession::new(
        CallPorts {
            llm: FakeLlm::with(Vec::new()),
            stt: Arc::new(FakeStt::default()),
            speech: call(Given::default()).speech,
        },
        CallSetup {
            user: UserId::OWNER,
            llm_key: Secret::new("sk-test").unwrap(),
            prompt: "teach".into(),
            language: ContentLanguage::It,
            saved_voice: None,
        },
    );
    session.ending = Some(CallEndReason::Teacher);
    let (_app, mut inbound) = mpsc::channel(1);
    let (outbound, mut events) = mpsc::channel(1);
    let calls = [("e1", "start_exercise"), ("z1", "open_door")]
        .map(|(id, name)| ToolCall {
            id: id.into(),
            name: name.into(),
            input: json!({}),
        })
        .into();
    let ran = session
        .run_tools(calls, false, &mut Inbox::default(), &mut inbound, &outbound)
        .await;
    assert!(matches!(
        ran,
        Ok(Ran {
            pauses: false,
            reached_app: false
        })
    ));
    assert!(events.try_recv().is_err());
    assert_eq!(
        session.history[0].parts,
        [
            result("e1", "error: unknown_block"),
            Part::ToolResult {
                tool_use_id: "z1".into(),
                content: "error: unknown_tool".into(),
                is_error: true,
            },
        ]
    );
}

#[tokio::test]
async fn hanging_up_while_a_result_is_awaited_closes_the_call() {
    let mut c = call(Given {
        replies: vec![exercise(Some("Ora tu."))],
        ..Given::default()
    });
    c.sentence().await;
    c.tool_call("start_exercise").await;
    c.hang_up().await;
}

#[tokio::test]
async fn a_model_that_keeps_calling_tools_is_made_to_speak() {
    let show = || calling(None, &[("s", "show_block", json!({"block_id": "p"}))]);
    let mut replies: Vec<_> = (0..MAX_ROUNDS).map(|_| show()).collect();
    // The last request forbids tools; a call made anyway is not run.
    replies.push(calling(
        Some("Eccomi."),
        &[("s9", "show_block", json!({"block_id": "p"}))],
    ));
    let mut c = call(Given {
        replies,
        heard: vec![Hear::Text("aspetta")],
        ..Given::default()
    });
    for round in 1..=MAX_ROUNDS {
        let id = c.tool_call("show_block").await;
        if round == MAX_ROUNDS {
            c.say().await;
        }
        c.answer(&id, "ok").await;
    }
    c.sentence().await;
    c.turn_end(1).await;
    let requests = c.requests();
    let last = requests.last().unwrap();
    assert_eq!(requests.len(), MAX_ROUNDS as usize + 1);
    assert_eq!(last.tool_choice, ToolChoice::None);
    assert_eq!(requests[0].tool_choice, ToolChoice::Auto);
    assert_eq!(texts(last.messages.last().unwrap()), ["aspetta"]);
    c.hang_up().await;
}

#[tokio::test]
async fn a_message_during_the_goodbye_starts_no_turn() {
    let mut c = call(Given {
        replies: vec![end_call(Some("Ciao."), "lesson_finished")],
        ..Given::default()
    });
    c.sentence().await;
    let id = c.tool_call("end_call").await;
    c.app("[time_limit]").await;
    c.answer(&id, "ok").await;
    c.turn_end(1).await;
    c.played(1).await;
    c.ended(CallEndReason::Teacher).await;
}

#[tokio::test]
async fn an_exercise_is_refused_once_the_time_is_up() {
    let gate = Arc::new(Notify::new());
    let mut first = vec![Step::Wait(gate.clone())];
    first.extend(exercise(None));
    let mut c = call(Given {
        replies: vec![first, reply("Ciao.")],
        ..Given::default()
    });
    c.asked(1).await;
    c.app("[time_limit]").await;
    c.settle().await;
    gate.notify_one();
    // No tool call reaches the app.
    c.sentence().await;
    c.turn_end(1).await;
    assert_eq!(
        c.requests()[1].messages.last().unwrap().parts,
        [result("e1", "error: unknown_block")]
    );
    // The message itself is answered next, with nothing left to say.
    c.turn_end(2).await;
    c.hang_up().await;
}

#[tokio::test]
async fn an_input_that_is_not_an_object_is_refused_and_replayed_empty() {
    let mut c = call(Given {
        replies: vec![
            calling(None, &[("s1", "show_block", json!("{\"block_id\": \"p"))]),
            reply("Ecco."),
        ],
        ..Given::default()
    });
    c.sentence().await;
    c.turn_end(1).await;
    let messages = c.requests()[1].messages.clone();
    assert_eq!(
        messages[1].parts,
        [Part::ToolUse {
            id: "s1".into(),
            name: "show_block".into(),
            input: json!({}),
        }]
    );
    assert_eq!(
        messages[2].parts,
        [Part::ToolResult {
            tool_use_id: "s1".into(),
            content: "error: invalid_arguments".into(),
            is_error: true,
        }]
    );
    c.hang_up().await;
}

#[test]
fn only_the_latest_queued_utterances_are_kept() {
    let mut inbox = Inbox::default();
    for n in (0u8..).take(MAX_QUEUED_UTTERANCES + 1) {
        inbox.push_utterance(vec![n]);
    }
    assert_eq!(inbox.utterances.len(), MAX_QUEUED_UTTERANCES);
    assert_eq!(inbox.utterances[0], [1]);
}

#[test]
fn abbreviations_and_decimals_do_not_end_a_sentence() {
    let mut splitter = SentenceSplitter::default();
    assert_eq!(
        splitter.push("Il Dr. Rossi usa, p. es. e.g. (pag. 3) il valore 1.3 oggi. Poi "),
        ["Il Dr. Rossi usa, p. es. e.g. (pag. 3) il valore 1.3 oggi."]
    );
    assert_eq!(splitter.push("no. Basta. "), ["Poi no.", "Basta."]);
}

#[test]
fn sentences_are_cut_at_punctuation_before_a_space_only() {
    let mut splitter = SentenceSplitter::default();
    assert_eq!(splitter.push("Vale 3.14"), Vec::<String>::new());
    assert_eq!(splitter.push(", «vero?"), Vec::<String>::new());
    assert_eq!(splitter.push("» Sì! ..."), ["Vale 3.14, «vero?»", "Sì!"]);
    assert_eq!(splitter.flush(), None);
}

#[test]
fn an_ellipsis_ends_a_sentence() {
    let mut splitter = SentenceSplitter::default();
    assert_eq!(
        splitter.push("Aspetta... Poi vediamo, e.g. domani. "),
        ["Aspetta...", "Poi vediamo, e.g. domani."]
    );
}

#[test]
fn the_queued_app_messages_are_capped_dropping_the_oldest() {
    let mut inbox = Inbox::default();
    inbox.push_message("[time_limit]".into());
    for n in 1..=MAX_QUEUED_MESSAGES {
        inbox.push_message(n.to_string());
    }
    let kept: Vec<_> = inbox.messages.iter().map(String::as_str).collect();
    assert_eq!(kept, ["1", "2", "3", "4", "5", "6", "7", "8"]);
    // What the dropped message announced still holds.
    assert!(inbox.time_limit);
}
