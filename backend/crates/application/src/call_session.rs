//! One voice call, turn by turn (change `build-turn-based-voice-call`): the
//! teacher opens, the learner's utterance is transcribed, the reply of the
//! user's model is spoken sentence by sentence while it is still being
//! generated. The teacher's tool calls are run by the app, whose results go
//! back to the model; the app's own messages reach it as user messages.
//!
//! The session knows nothing about the connection: the transport turns wire
//! frames into [`CallInput`] and [`CallOutput`] into wire frames. The
//! conversation lives in this value only and is dropped with it: nothing of it
//! is stored or logged.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use domain::llm::{
    LlmError, LlmEvent, LlmMessage, LlmProvider, LlmRequest, LlmRole, MessageRole, Part,
    SystemBlock, ToolChoice, ToolDef,
};
use domain::{
    AudioEncoding, AudioStream, ContentLanguage, OneChunk, Secret, SpeechError, SpeechTranscriber,
    SynthesizedClip, TranscribeError, UserId, collect_finals,
};
use serde_json::Value;
use tokio::sync::{mpsc, watch};

use crate::audio::{AudioError, ClipCache};
use crate::llm_keys::with_key;
use crate::prompts::TeacherPrompts;

/// The tool result for a `start_exercise` made before anything was said in the
/// reply: the call is not sent to the app and does not pause, and the model is
/// told what to say before trying again.
pub const SPEAK_FIRST: &str = "error: speak_first: the exercise did not open because you said nothing first; say your comment aloud (after a wrong or partial result: the idea that went wrong, without the solution), then call start_exercise again";

/// The longest utterance accepted: 120 s of 16 kHz mono 16-bit PCM.
pub const MAX_UTTERANCE_BYTES: usize = 120 * 16_000 * 2;

/// Shorter than the adapters' own timeouts: a learner is waiting on the line.
pub const STT_TIMEOUT: Duration = Duration::from_secs(20);
/// Per attempt at one sentence.
pub const TTS_TIMEOUT: Duration = Duration::from_secs(10);
/// Failed turns in a row that end the call.
const MAX_FAILED_TURNS: u32 = 3;
/// Tool rounds in one turn, so that a model that keeps calling tools cannot
/// hold the learner for ever. It is then asked to speak without them.
const MAX_ROUNDS: u32 = 5;
/// How the app's answer to `start_exercise` begins when the call pauses.
const PAUSED_RESULT: &str = "paused, waiting";
const EXERCISE_RESULT_TAG: &str = "[exercise_result]";
const TIME_LIMIT_TAG: &str = "[time_limit]";
/// Utterances kept while a turn is being made; each can be 120 s of audio.
const MAX_QUEUED_UTTERANCES: usize = 4;
/// App messages kept while a turn is being made.
const MAX_QUEUED_MESSAGES: usize = 8;

/// What the app says to the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallInput {
    /// One whole utterance: PCM s16le, 16 kHz, mono.
    Utterance(Vec<u8>),
    /// Every sentence of teacher turn `turn` has been played.
    PlaybackFinished {
        turn: u32,
    },
    ToolResult {
        id: String,
        result: String,
    },
    /// A message the app writes for the teacher (`[exercise_result]`...).
    AppMessage {
        text: String,
    },
    End,
}

/// What the session says to the app.
#[derive(Debug, Clone, PartialEq)]
pub enum CallOutput {
    /// One sentence of teacher speech, an Ogg Opus clip.
    TeacherAudio {
        turn: u32,
        /// Position in the turn, from 1.
        seq: u32,
        duration_ms: u32,
        audio: Vec<u8>,
    },
    /// A provider failure left this turn without speech; its `TurnEnd`
    /// follows.
    TurnFailed { turn: u32 },
    /// No more sentences in this turn.
    TurnEnd { turn: u32 },
    ToolCall {
        id: String,
        name: String,
        arguments: Value,
    },
    /// The last event: the transport closes the connection after it.
    End { reason: CallEndReason },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallEndReason {
    Teacher,
    TimeLimit,
    App,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallState {
    /// Waiting for the learner.
    Listening,
    Transcribing,
    /// The model was asked and no speech has been sent yet.
    Replying,
    /// Teacher speech is on its way or playing.
    Speaking,
    /// Waiting on an exercise: no reply until the app or the learner speaks.
    Paused,
    Ended,
}

/// How a call that did not fail finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallClosure {
    /// The [`CallOutput::End`] with this reason was sent.
    Ended(CallEndReason),
    /// The connection went away.
    Disconnected,
}

#[derive(Debug, thiserror::Error)]
pub enum CallSessionError {
    #[error("no remote voice is available")]
    NoRemoteVoice,
    #[error(transparent)]
    Transcription(#[from] TranscribeError),
    #[error(transparent)]
    Llm(#[from] LlmError),
    #[error(transparent)]
    Speech(#[from] AudioError),
}

impl CallSessionError {
    /// What may be logged: provider text can echo the lesson or the speech.
    #[must_use]
    pub fn log_summary(&self) -> String {
        match self {
            Self::NoRemoteVoice => self.to_string(),
            Self::Transcription(_) => "speech-to-text failed".to_owned(),
            Self::Llm(e) => e.log_summary(),
            Self::Speech(e) => e.log_kind(),
        }
    }
}

/// What the session works with; shared by all calls.
#[derive(Clone)]
pub struct CallPorts {
    pub llm: Arc<dyn LlmProvider>,
    pub stt: Arc<dyn SpeechTranscriber>,
    /// Owns the remote voice and the monthly character count.
    pub speech: Arc<ClipCache>,
}

/// What one call is about. Deliberately not `Debug`: the prompt is never
/// logged.
pub struct CallSetup {
    pub user: UserId,
    pub llm_key: Secret,
    /// The per-session prompt (teacher prompt and lesson).
    pub prompt: String,
    pub language: ContentLanguage,
    /// The read-aloud voice the user chose, if any.
    pub saved_voice: Option<String>,
}

/// Why the session loop stops.
enum Stop {
    Closed(CallClosure),
    Failed(CallSessionError),
}

impl<E: Into<CallSessionError>> From<E> for Stop {
    fn from(e: E) -> Self {
        Self::Failed(e.into())
    }
}

const DISCONNECTED: Stop = Stop::Closed(CallClosure::Disconnected);
const APP_ENDED: Stop = Stop::Closed(CallClosure::Ended(CallEndReason::App));

pub struct CallSession {
    ports: CallPorts,
    setup: CallSetup,
    history: Vec<LlmMessage>,
    tools: Vec<ToolDef>,
    /// Waiting on an exercise. A doubt answered meanwhile does not end it,
    /// only the exercise result does.
    paused: bool,
    /// Set by `end_call`: the call ends once the teacher has been heard.
    ending: Option<CallEndReason>,
    /// Number of the last teacher turn.
    turn: u32,
    failed_in_a_row: u32,
    state: watch::Sender<CallState>,
}

impl CallSession {
    #[must_use]
    pub fn new(ports: CallPorts, setup: CallSetup) -> Self {
        Self {
            ports,
            setup,
            history: Vec::new(),
            tools: teacher_tools(),
            paused: false,
            ending: None,
            turn: 0,
            failed_in_a_row: 0,
            state: watch::Sender::new(CallState::Listening),
        }
    }

    /// Follows the state of the session, also while [`Self::run`] owns it.
    #[must_use]
    pub fn state(&self) -> watch::Receiver<CallState> {
        self.state.subscribe()
    }

    /// Runs the call from the opening turn to its end. A closed `inbound` or
    /// `outbound` means the connection is gone. A provider failure costs one
    /// turn; on one that no retry can mend, or too many in a row, the app is
    /// told the call ended in error before the error is returned.
    pub async fn run(
        mut self,
        mut inbound: mpsc::Receiver<CallInput>,
        outbound: mpsc::Sender<CallOutput>,
    ) -> Result<CallClosure, CallSessionError> {
        let user = self.setup.user;
        let key = self.setup.llm_key.clone();
        // The scope is what makes the tokens of the call count for the user.
        let stop = with_key(user, key, self.converse(&mut inbound, &outbound)).await;
        self.state.send_replace(CallState::Ended);
        match stop {
            Stop::Closed(closure) => {
                if let CallClosure::Ended(reason) = closure {
                    // A connection already gone needs no goodbye.
                    let _ = outbound.send(CallOutput::End { reason }).await;
                }
                Ok(closure)
            }
            Stop::Failed(error) => {
                tracing::warn!(error = %error.log_summary(), "a voice call failed");
                let reason = CallEndReason::Error;
                let _ = outbound.send(CallOutput::End { reason }).await;
                Err(error)
            }
        }
    }

    async fn converse(
        &mut self,
        inbound: &mut mpsc::Receiver<CallInput>,
        outbound: &mpsc::Sender<CallOutput>,
    ) -> Stop {
        let Some(mut voice) = self
            .ports
            .speech
            .live_voice(self.setup.saved_voice.as_deref())
        else {
            return Stop::Failed(CallSessionError::NoRemoteVoice);
        };
        // A model answers only to a user message, and the learner has not
        // said anything yet.
        let opening = TeacherPrompts::embedded().opening.trim();
        self.push_user(vec![Part::Text(opening.to_owned())]);
        let mut inbox = Inbox::default();
        let mut opening = true;
        let mut reply_due = true;
        loop {
            if reply_due {
                if let Err(stop) = self
                    .exchange(&mut inbox, true, opening, &mut voice, inbound, outbound)
                    .await
                {
                    return stop;
                }
                (opening, reply_due) = (false, false);
            }
            // What the app wrote during the last reply is answered first, all
            // of it at once.
            if self.ending.is_none() && !inbox.messages.is_empty() {
                for text in std::mem::take(&mut inbox.messages) {
                    self.add_app_message(text);
                }
                reply_due = true;
                continue;
            }
            let Some(input) = inbound.recv().await else {
                return DISCONNECTED;
            };
            let state = *self.state.borrow();
            match input {
                CallInput::End => return APP_ENDED,
                CallInput::PlaybackFinished { turn }
                    if turn == self.turn && state == CallState::Speaking =>
                {
                    if let Some(reason) = self.ending {
                        return Stop::Closed(CallClosure::Ended(reason));
                    }
                    self.state.send_replace(self.resting());
                }
                // No barge-in: speech over the teacher is dropped.
                CallInput::Utterance(pcm)
                    if self.ending.is_none()
                        && matches!(state, CallState::Listening | CallState::Paused) =>
                {
                    inbox.push_utterance(pcm);
                    if let Err(stop) = self
                        .exchange(&mut inbox, false, false, &mut voice, inbound, outbound)
                        .await
                    {
                        return stop;
                    }
                }
                // Nothing is answered once the teacher has hung up.
                CallInput::AppMessage { text } if self.ending.is_none() => {
                    inbox.push_message(text);
                }
                // A tool result nobody waits for, and what is out of turn.
                CallInput::Utterance(_)
                | CallInput::PlaybackFinished { .. }
                | CallInput::ToolResult { .. }
                | CallInput::AppMessage { .. } => {}
            }
        }
    }

    /// The state between two turns.
    fn resting(&self) -> CallState {
        if self.paused {
            CallState::Paused
        } else {
            CallState::Listening
        }
    }

    fn add_app_message(&mut self, text: String) {
        if text.starts_with(EXERCISE_RESULT_TAG) {
            self.paused = false;
        }
        self.push_user(vec![Part::Text(text)]);
    }

    /// One teacher turn: transcribes what the learner said, asks the model
    /// and runs the tools it calls until it has nothing more to say. Utterances
    /// that arrive before the teacher is heard are part of the same question:
    /// the pending reply is dropped and asked again with them.
    /// `unanswered`: the history already holds something to reply to.
    async fn exchange(
        &mut self,
        inbox: &mut Inbox,
        mut unanswered: bool,
        opening: bool,
        voice: &mut String,
        inbound: &mut mpsc::Receiver<CallInput>,
        outbound: &mpsc::Sender<CallOutput>,
    ) -> Result<(), Stop> {
        let mut progress = Progress {
            turn: self.turn + 1,
            seq: 0,
            spoken: Vec::new(),
        };
        let mut failure = None;
        let mut pauses = false;
        let mut retried = false;
        let mut reached_app = false;
        let mut rounds = 0;
        loop {
            while let Some(pcm) = inbox.utterances.pop_front() {
                // Less than one sample is silence; too long breaks the protocol.
                if pcm.len() < 2 || pcm.len() > MAX_UTTERANCE_BYTES {
                    continue;
                }
                self.state.send_replace(CallState::Transcribing);
                let transcription = self.transcribe(pcm);
                let Listened::Done(heard) =
                    self.listen(inbound, inbox, false, transcription).await?
                else {
                    continue;
                };
                match heard {
                    Ok(text) if text.trim().is_empty() => {}
                    Ok(text) => {
                        self.push_user(vec![Part::Text(text.trim().to_owned())]);
                        unanswered = true;
                    }
                    Err(error) => {
                        let error = CallSessionError::from(error);
                        tracing::warn!(error = %error.log_summary(), "an utterance was lost");
                        failure = Some(error);
                    }
                }
            }
            if !unanswered {
                // A turn with no audio, so the app is not left waiting.
                break;
            }

            if progress.seq == 0 {
                self.state.send_replace(CallState::Replying);
            }
            let (seq, said) = (progress.seq, progress.spoken.len());
            let choice = if rounds == MAX_ROUNDS {
                ToolChoice::None
            } else {
                ToolChoice::Auto
            };
            let reply = self.reply(choice, voice, &mut progress, outbound);
            let Listened::Done(reply) = self.listen(inbound, inbox, true, reply).await? else {
                continue;
            };
            let reply = reply?;
            let heard = progress.seq > seq;
            let mut parts = reply.history(&progress.spoken[said..]);
            // A provider that calls a tool it was told not to use is not obeyed.
            if choice == ToolChoice::None {
                parts.retain(|p| !matches!(p, Part::ToolUse { .. }));
            }
            let calls: Vec<ToolCall> = parts.iter().filter_map(ToolCall::from_part).collect();
            // Providers refuse a replayed input that is not an object, which
            // would end the call.
            for part in &mut parts {
                if let Part::ToolUse { input, .. } = part
                    && !input.is_object()
                {
                    *input = Value::Object(serde_json::Map::new());
                }
            }
            // Only what the learner heard, or what was done, is part of the
            // conversation.
            if heard || !calls.is_empty() {
                self.history.push(LlmMessage {
                    role: MessageRole::Assistant,
                    parts,
                    cache_breakpoint: false,
                });
            }
            failure = reply.failure.or(failure);
            if calls.is_empty() {
                if opening && !retried && progress.seq == 0 && failure.is_some() {
                    retried = true;
                    failure = None;
                    continue;
                }
                break;
            }
            rounds += 1;
            // A pause only follows speech, over which the learner cannot
            // talk, so nothing they said is left to answer.
            // All of this reply's audio is out, also what was written after
            // a call.
            let spoke = progress.seq > 0;
            let ran = self
                .run_tools(calls, spoke, inbox, inbound, outbound)
                .await?;
            pauses = ran.pauses;
            reached_app |= ran.reached_app;
            if self.ending.is_some() || pauses {
                break;
            }
        }
        // An opening the app ran a tool of did open the call.
        let opening_failed = opening && !reached_app;
        self.finish_turn(progress.seq, pauses, opening_failed, failure, outbound)
            .await
    }

    async fn finish_turn(
        &mut self,
        clips: u32,
        pauses: bool,
        opening: bool,
        failure: Option<CallSessionError>,
        outbound: &mpsc::Sender<CallOutput>,
    ) -> Result<(), Stop> {
        if clips > 0 {
            self.failed_in_a_row = 0;
        }
        // The app sends no "playback finished" for a turn with no audio, so
        // the state cannot wait for it.
        if pauses || clips == 0 {
            self.state.send_replace(self.resting());
        }
        match failure {
            Some(error) if clips == 0 => {
                if opening {
                    // Without an opening there is no call: this failure is the last.
                    self.failed_in_a_row = MAX_FAILED_TURNS - 1;
                }
                self.failed_turn(error, outbound).await?;
            }
            _ => self.end_turn(outbound).await?,
        }
        match self.ending {
            Some(reason) if clips == 0 => Err(Stop::Closed(CallClosure::Ended(reason))),
            Some(_) => {
                self.state.send_replace(CallState::Speaking);
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// Has the app run the calls, in order, and adds their results to the
    /// conversation. `spoke`: the teacher has been heard in this turn.
    async fn run_tools(
        &mut self,
        calls: Vec<ToolCall>,
        spoke: bool,
        inbox: &mut Inbox,
        inbound: &mut mpsc::Receiver<CallInput>,
        outbound: &mpsc::Sender<CallOutput>,
    ) -> Result<Ran, Stop> {
        let mut results = Vec::new();
        let mut ran = Ran::default();
        for ToolCall { id, name, input } in calls {
            let known = self
                .tools
                .iter()
                .any(|t| matches!(t, ToolDef::Function { name: n, .. } if *n == name));
            let (content, is_error) = if !known {
                ("error: unknown_tool".to_owned(), true)
            } else if !input.is_object() {
                ("error: invalid_arguments".to_owned(), true)
            } else if name == "start_exercise" && (self.ending.is_some() || inbox.time_limit) {
                // The app is on its way out: it must not pause.
                ("error: unknown_block".to_owned(), false)
            } else if name == "start_exercise" && !spoke {
                // The learner would be sent to the exercise without a word.
                (SPEAK_FIRST.to_owned(), true)
            } else {
                if name == "end_call" {
                    self.ending = Some(if input["reason"] == "time_limit" {
                        CallEndReason::TimeLimit
                    } else {
                        CallEndReason::Teacher
                    });
                }
                let call = CallOutput::ToolCall {
                    id: id.clone(),
                    name: name.clone(),
                    arguments: input,
                };
                send(outbound, call).await?;
                ran.reached_app = true;
                let result = self.tool_result(&id, inbox, inbound).await?;
                if name == "start_exercise" && result.starts_with(PAUSED_RESULT) {
                    self.paused = true;
                    ran.pauses = true;
                }
                (result, false)
            };
            results.push(Part::ToolResult {
                tool_use_id: id,
                content,
                is_error,
            });
        }
        self.push_user(results);
        Ok(ran)
    }

    /// Waits for the app's answer to one call, keeping what else it says.
    async fn tool_result(
        &self,
        id: &str,
        inbox: &mut Inbox,
        inbound: &mut mpsc::Receiver<CallInput>,
    ) -> Result<String, Stop> {
        loop {
            match inbound.recv().await {
                None => return Err(DISCONNECTED),
                Some(CallInput::ToolResult {
                    id: answered,
                    result,
                }) if answered == id => {
                    return Ok(result);
                }
                Some(input) => {
                    self.keep(input, inbox)?;
                }
            }
        }
    }

    /// Queues what the app says while a turn is being made; `true` for an
    /// utterance that belongs to it.
    fn keep(&self, input: CallInput, inbox: &mut Inbox) -> Result<bool, Stop> {
        match input {
            CallInput::End => return Err(APP_ENDED),
            // No barge-in once the teacher is heard.
            CallInput::Utterance(pcm) if *self.state.borrow() != CallState::Speaking => {
                inbox.push_utterance(pcm);
                return Ok(true);
            }
            CallInput::AppMessage { text } => inbox.push_message(text),
            CallInput::Utterance(_)
            | CallInput::PlaybackFinished { .. }
            | CallInput::ToolResult { .. } => {}
        }
        Ok(false)
    }

    /// Runs `work` while still listening to the app, which may hang up at any
    /// moment; dropping `work` cancels the provider requests. An utterance
    /// heard before the teacher speaks is queued and, if `interruptible`,
    /// stops `work`.
    async fn listen<T>(
        &self,
        inbound: &mut mpsc::Receiver<CallInput>,
        inbox: &mut Inbox,
        interruptible: bool,
        work: impl Future<Output = T>,
    ) -> Result<Listened<T>, Stop> {
        tokio::pin!(work);
        loop {
            tokio::select! {
                // The app first: what it already said must not lose a race
                // against the work it would interrupt.
                biased;
                input = inbound.recv() => {
                    let Some(input) = input else {
                        return Err(DISCONNECTED);
                    };
                    if self.keep(input, inbox)? && interruptible {
                        return Ok(Listened::Interrupted);
                    }
                }
                done = &mut work => return Ok(Listened::Done(done)),
            }
        }
    }

    async fn end_turn(&mut self, outbound: &mpsc::Sender<CallOutput>) -> Result<(), Stop> {
        self.turn += 1;
        send(outbound, CallOutput::TurnEnd { turn: self.turn }).await
    }

    async fn failed_turn(
        &mut self,
        error: CallSessionError,
        outbound: &mpsc::Sender<CallOutput>,
    ) -> Result<(), Stop> {
        let turn = self.turn + 1;
        send(outbound, CallOutput::TurnFailed { turn }).await?;
        self.end_turn(outbound).await?;
        self.failed_in_a_row += 1;
        if self.failed_in_a_row >= MAX_FAILED_TURNS {
            return Err(Stop::Failed(error));
        }
        Ok(())
    }

    async fn transcribe(&self, pcm: Vec<u8>) -> Result<String, TranscribeError> {
        let audio = AudioStream {
            encoding: AudioEncoding::Pcm16kMono,
            chunks: OneChunk::boxed(pcm),
        };
        let language = Some(self.setup.language.code());
        let transcription = async {
            let events = self.ports.stt.transcribe_stream(audio, language).await?;
            Ok(collect_finals(events).await?.text)
        };
        tokio::time::timeout(STT_TIMEOUT, transcription)
            .await
            .map_err(|_| TranscribeError::Unavailable("timeout".into()))?
    }

    fn request(&self, tool_choice: ToolChoice) -> LlmRequest {
        let mut request = LlmRequest::new(LlmRole::Tutor, "call.teacher");
        request.system.push(SystemBlock {
            text: self.setup.prompt.clone(),
            cache_breakpoint: true,
        });
        request.messages.clone_from(&self.history);
        // Moves forward with the conversation, so each turn reads the
        // previous ones from the cache.
        if let Some(last) = request.messages.last_mut() {
            last.cache_breakpoint = true;
        }
        request.tools.clone_from(&self.tools);
        request.tool_choice = tool_choice;
        request.api_key = Some(self.setup.llm_key.clone());
        request
    }

    /// Generation and speech run side by side, so the first sentence is sent
    /// while the model is still writing the next ones.
    async fn reply(
        &self,
        tool_choice: ToolChoice,
        voice: &mut String,
        progress: &mut Progress,
        outbound: &mpsc::Sender<CallOutput>,
    ) -> Result<Reply, Stop> {
        let (sentences_in, sentences_out) = mpsc::unbounded_channel::<String>();
        let mut parts = Vec::new();
        // A failed generation must not cancel the speech of what it did say.
        let request = self.request(tool_choice);
        let generate =
            async { Ok::<_, Stop>(self.generate(request, &mut parts, sentences_in).await) };
        let speak = self.speak(sentences_out, voice, progress, outbound);
        let (generated, unsaid) = tokio::try_join!(generate, speak)?;
        let skipped = unsaid.is_some();
        let (failed, failure) = match generated {
            Ok(()) => (false, unsaid),
            Err(error) if is_fatal(&error) => return Err(error.into()),
            Err(error) => {
                tracing::warn!(error = %error.log_summary(), "a teacher reply failed");
                (true, Some(error.into()))
            }
        };
        // Providers number the blocks; the stream may interleave them.
        parts.sort_by_key(|(block, _)| *block);
        Ok(Reply {
            parts: parts.into_iter().map(|(_, part)| part).collect(),
            failed,
            skipped,
            failure,
        })
    }

    /// Asks the model once, collects the blocks of its message and cuts its
    /// text into sentences. The sender is dropped on return, which ends the
    /// speech.
    async fn generate(
        &self,
        request: LlmRequest,
        parts: &mut Vec<(u32, Part)>,
        sentences: mpsc::UnboundedSender<String>,
    ) -> Result<(), LlmError> {
        // The receiver lives as long as the reply.
        let say = |sentence| {
            let _ = sentences.send(sentence);
        };
        let mut stream = self.ports.llm.stream(request).await?;
        let mut splitter = SentenceSplitter::default();
        let mut current_block = None;
        let mut finished = false;
        while let Some(event) = stream.next().await {
            match event? {
                LlmEvent::TextDelta { block, text } => {
                    // Two text blocks are never one sentence.
                    if current_block.replace(block).is_some_and(|b| b != block) {
                        splitter.flush().into_iter().for_each(say);
                    }
                    splitter.push(&text).into_iter().for_each(say);
                    match parts.iter_mut().find(|(b, _)| *b == block) {
                        Some((_, Part::Text(t))) => t.push_str(&text),
                        _ => parts.push((block, Part::Text(text))),
                    }
                }
                // What was said before a tool call must not wait for the text
                // after it.
                LlmEvent::ToolCallStarted { .. } => splitter.flush().into_iter().for_each(say),
                LlmEvent::ToolCallFinished {
                    block,
                    id,
                    name,
                    input,
                } => parts.push((block, Part::ToolUse { id, name, input })),
                LlmEvent::ProviderBlock {
                    block,
                    provider,
                    payload,
                } => parts.push((block, Part::ProviderBlock { provider, payload })),
                LlmEvent::Finished { .. } => finished = true,
                _ => {}
            }
        }
        if !finished {
            return Err(LlmError::MalformedResponse(
                "stream ended without a stop reason".into(),
            ));
        }
        splitter.flush().into_iter().for_each(say);
        Ok(())
    }

    /// Speaks the sentences of one generation; a turn may have several, so
    /// the numbering is kept in `progress`.
    async fn speak(
        &self,
        mut sentences: mpsc::UnboundedReceiver<String>,
        voice: &mut String,
        progress: &mut Progress,
        outbound: &mpsc::Sender<CallOutput>,
    ) -> Result<Option<CallSessionError>, Stop> {
        let mut unsaid = None;
        while let Some(sentence) = sentences.recv().await {
            let clips = match self.synthesize(&sentence, voice).await {
                Ok(clips) => clips,
                Err(error @ CallSessionError::NoRemoteVoice) => return Err(Stop::Failed(error)),
                Err(error) => {
                    tracing::warn!(error = %error.log_summary(), "a sentence was skipped");
                    unsaid = Some(error);
                    continue;
                }
            };
            for clip in clips {
                progress.seq += 1;
                self.state.send_replace(CallState::Speaking);
                let audio = CallOutput::TeacherAudio {
                    turn: progress.turn,
                    seq: progress.seq,
                    duration_ms: clip.duration_ms,
                    audio: clip.audio,
                };
                send(outbound, audio).await?;
            }
            progress.spoken.push(sentence);
        }
        Ok(unsaid)
    }

    /// One sentence, tried twice. A voice the engine no longer takes is
    /// replaced, for the rest of the call, by the remote default.
    async fn synthesize(
        &self,
        sentence: &str,
        voice: &mut String,
    ) -> Result<Vec<SynthesizedClip>, CallSessionError> {
        let first = match self.synthesize_once(sentence, voice).await {
            Ok(clips) => return Ok(clips),
            Err(error) => error,
        };
        if let AudioError::Speech(
            refused @ (SpeechError::VoiceNotAllowed(_) | SpeechError::UnknownVoice),
        ) = first
        {
            if matches!(refused, SpeechError::VoiceNotAllowed(_)) {
                self.ports.speech.remove_external_voice(voice);
            }
            *voice = self
                .ports
                .speech
                .live_voice(None)
                .ok_or(CallSessionError::NoRemoteVoice)?;
        }
        Ok(self.synthesize_once(sentence, voice).await?)
    }

    async fn synthesize_once(
        &self,
        sentence: &str,
        voice: &str,
    ) -> Result<Vec<SynthesizedClip>, AudioError> {
        let synthesis = async {
            let mut speech = self
                .ports
                .speech
                .speak_live(sentence, voice, self.setup.language)
                .await?;
            // Whole before any of it is sent, so a retry never repeats words.
            let mut clips = Vec::new();
            while let Some(clip) = speech.next().await {
                clips.push(clip?);
            }
            if clips.is_empty() {
                return Err(SpeechError::Failed("the engine sent no audio".into()).into());
            }
            Ok(clips)
        };
        tokio::time::timeout(TTS_TIMEOUT, synthesis)
            .await
            .map_err(|_| AudioError::Speech(SpeechError::Unavailable("timeout".into())))?
    }

    /// Adds what the learner, the app or its tools said. Models want roles to
    /// alternate, so it joins a user message the teacher gave no answer to.
    fn push_user(&mut self, parts: Vec<Part>) {
        match self.history.last_mut() {
            Some(last) if last.role == MessageRole::User => last.parts.extend(parts),
            _ => self.history.push(LlmMessage {
                role: MessageRole::User,
                parts,
                cache_breakpoint: false,
            }),
        }
    }
}

/// The tools of the teacher prompt.
fn teacher_tools() -> Vec<ToolDef> {
    // Invariant: the file is compiled in, and the tests check that every one
    // of its tools reaches the model.
    let file: Value = serde_json::from_str(TeacherPrompts::embedded().tools).unwrap_or_default();
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    file["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| ToolDef::Function {
            name: text(&t["name"]),
            description: text(&t["description"]),
            input_schema: t["input_schema"].clone(),
        })
        .collect()
}

/// What the app said that is still to be handled.
#[derive(Default)]
struct Inbox {
    utterances: VecDeque<Vec<u8>>,
    messages: VecDeque<String>,
    /// The app said the time is up: the call is about to end.
    time_limit: bool,
}

impl Inbox {
    /// Drops the oldest beyond the cap: the latest words matter most.
    fn push_utterance(&mut self, pcm: Vec<u8>) {
        if self.utterances.len() == MAX_QUEUED_UTTERANCES {
            self.utterances.pop_front();
        }
        self.utterances.push_back(pcm);
    }

    fn push_message(&mut self, text: String) {
        self.time_limit |= text.starts_with(TIME_LIMIT_TAG);
        if self.messages.len() == MAX_QUEUED_MESSAGES {
            self.messages.pop_front();
        }
        self.messages.push_back(text);
    }
}

/// One answer of the model.
struct Reply {
    /// The blocks of its message, in order.
    parts: Vec<Part>,
    /// The generation broke off.
    failed: bool,
    /// Some sentence could not be spoken.
    skipped: bool,
    /// Why something was left unsaid, if a provider failed.
    failure: Option<CallSessionError>,
}

impl Reply {
    /// The assistant message to keep, given the sentences that were spoken. A
    /// reply heard whole is kept as the model wrote it, since providers want
    /// their own blocks back unchanged and in order.
    fn history(&self, spoken: &[String]) -> Vec<Part> {
        let mut said = (!spoken.is_empty()).then(|| Part::Text(spoken.join(" ")));
        if self.failed {
            // Its tool calls are never run, so they must not be kept either.
            return said.into_iter().collect();
        }
        self.parts
            .iter()
            .filter_map(|part| match part {
                Part::Text(_) if self.skipped => said.take(),
                Part::Text(t) if t.trim().is_empty() => None,
                other => Some(other.clone()),
            })
            .collect()
    }
}

struct ToolCall {
    id: String,
    name: String,
    input: Value,
}

/// What running the calls of one reply did.
#[derive(Default)]
struct Ran {
    pauses: bool,
    /// Some call was sent to the app, not only answered by the session.
    reached_app: bool,
}

impl ToolCall {
    fn from_part(part: &Part) -> Option<Self> {
        match part {
            Part::ToolUse { id, name, input } => Some(Self {
                id: id.clone(),
                name: name.clone(),
                input: input.clone(),
            }),
            _ => None,
        }
    }
}

/// What one teacher turn has said so far.
struct Progress {
    turn: u32,
    /// Clips sent; the number of the last one.
    seq: u32,
    spoken: Vec<String>,
}

enum Listened<T> {
    Done(T),
    /// The learner said more before the teacher was heard.
    Interrupted,
}

async fn send(outbound: &mpsc::Sender<CallOutput>, event: CallOutput) -> Result<(), Stop> {
    outbound.send(event).await.map_err(|_| DISCONNECTED)
}

/// Failures that asking again cannot mend: the call cannot go on.
fn is_fatal(error: &LlmError) -> bool {
    matches!(
        error,
        LlmError::Authentication
            | LlmError::CreditExhausted
            | LlmError::InvalidRequest(_)
            | LlmError::ContextTooLong
    )
}

/// Cuts streamed text into sentences to speak. A sentence ends at a line break
/// or at terminal punctuation followed by a space, so `3.14` is not cut.
#[derive(Default)]
struct SentenceSplitter {
    pending: String,
}

impl SentenceSplitter {
    /// The sentences completed by `delta`.
    fn push(&mut self, delta: &str) -> Vec<String> {
        self.pending.push_str(delta);
        let mut done = Vec::new();
        while let Some(end) = sentence_end(&self.pending) {
            let rest = self.pending.split_off(end);
            let sentence = std::mem::replace(&mut self.pending, rest);
            done.extend(speakable(&sentence));
        }
        done
    }

    /// What is pending, when no more of the sentence will come.
    fn flush(&mut self) -> Option<String> {
        speakable(&std::mem::take(&mut self.pending))
    }
}

/// Nothing to say in a piece with no letter nor digit.
fn speakable(sentence: &str) -> Option<String> {
    sentence
        .chars()
        .any(char::is_alphanumeric)
        .then(|| sentence.trim().to_owned())
}

/// Byte length of the first complete sentence of `text`.
fn sentence_end(text: &str) -> Option<usize> {
    let mut chars = text.char_indices().peekable();
    let mut terminated = false;
    while let Some((i, c)) = chars.next() {
        match c {
            '\n' | '。' | '？' | '！' => return Some(i + c.len_utf8()),
            '.' if is_abbreviation(&text[..i]) => terminated = false,
            '.' | '?' | '!' | '…' => terminated = true,
            // Closing marks belong to the sentence they follow.
            '"' | '\'' | ')' | ']' | '»' | '”' | '’' if terminated => {}
            _ => terminated = false,
        }
        if terminated && chars.peek().is_some_and(|(_, next)| next.is_whitespace()) {
            return Some(i + c.len_utf8());
        }
    }
    None
}

/// Abbreviations that do not end a sentence, in the languages of the topics.
/// `ecc.` and `etc.` can end one: it is then spoken with the next, which is
/// better than a cut in the middle.
const ABBREVIATIONS: &[&str] = &[
    "art", "cap", "cfr", "dott", "dr", "ecc", "es", "etc", "fig", "ing", "mr", "mrs", "ms", "pag",
    "par", "prof", "sig", "sr", "sra", "vs",
];

/// Whether a full stop after `before` belongs to its last word.
fn is_abbreviation(before: &str) -> bool {
    let word = before
        .rsplit(|c: char| !(c.is_alphanumeric() || c == '.'))
        .next()
        .unwrap_or_default();
    // Initials and dotted forms: `p. es.`, `e.g.`, `U.S.`. Single letters
    // only, so that the dots of an ellipsis still end a sentence.
    let initial = word.len() == 1 && word.chars().all(|c| c.is_ascii_alphabetic());
    let dotted = word.contains('.')
        && word.split('.').all(|part| {
            let mut letters = part.chars();
            letters.next().is_some_and(char::is_alphabetic) && letters.next().is_none()
        });
    initial || dotted || ABBREVIATIONS.iter().any(|a| a.eq_ignore_ascii_case(word))
}

#[cfg(test)]
#[path = "call_session_tests.rs"]
mod tests;
