//! The connection of a voice call: a WebSocket that carries one
//! [`CallSession`]. This module only moves bytes: it turns wire frames into
//! [`CallInput`] and [`CallOutput`] into wire frames, and stops the session
//! when the socket, the call or its time is over.
//!
//! Control events are JSON text frames with a `type`; audio is a binary frame.

use std::future::pending;
use std::time::Duration;

use application::{
    CallCloseCause, CallClosed, CallEndReason, CallInput, CallOutput, CallService, CallSession,
    MAX_CALL_SECONDS, MAX_UTTERANCE_BYTES,
};
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use domain::{CallId, UserId};
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio::time::{Instant, MissedTickBehavior, interval_at, timeout};

use crate::auth::AuthUser;
use crate::error::ApiError;
use crate::folders::path_id;
use crate::state::AppState;

/// A client that does not take a frame for this long is gone.
const WRITE_TIMEOUT: Duration = Duration::from_secs(15);
/// What is left after the call limit for the teacher to say goodbye.
const LIFETIME_MARGIN: Duration = Duration::from_secs(60);
/// Wait for the app's answer to our close frame.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
/// An utterance a little too long is ignored by the session; one far too long
/// is not even read, and closes the connection.
const MAX_MESSAGE_BYTES: usize = MAX_UTTERANCE_BYTES + 64 * 1024;
/// Events in flight each way: the socket, not a queue, sets the pace.
const CHANNEL_EVENTS: usize = 4;
/// Longest text frame read. Like an utterance a little too long, a longer one
/// is ignored.
const MAX_TEXT_BYTES: usize = 16 * 1024;

/// How a vanished app is noticed: one that says nothing, not even the pong
/// its WebSocket library answers a ping with, is gone.
#[derive(Debug, Clone, Copy)]
pub struct CallLiveness {
    pub ping_every: Duration,
    /// Longest silence of the app.
    pub idle_after: Duration,
}

impl Default for CallLiveness {
    fn default() -> Self {
        Self {
            ping_every: Duration::from_secs(20),
            idle_after: Duration::from_secs(60),
        }
    }
}

/// Order of the checks: the feature, the id, the call (`404` unknown or
/// foreign, `409` not connectable), then the upgrade itself, so that a request
/// that cannot upgrade does not use up the call's one connection.
pub async fn connect(
    State(state): State<AppState>,
    AuthUser(user): AuthUser,
    Path(call_id): Path<String>,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Result<Response, ApiError> {
    let (Some(calls), Some(ports)) = (state.calls.clone(), state.call_ports.clone()) else {
        return Err(ApiError::CallUnavailable);
    };
    let id = CallId::new(path_id(&call_id)?);
    let upgrade = match upgrade {
        Ok(upgrade) => upgrade,
        Err(rejection) => return Ok(rejection.into_response()),
    };
    let saved_voice = state.account.me(user).await?.tts_voice;
    let (setup, closed) = calls.connect(user, id, saved_voice).await?;

    let liveness = state.call_liveness;
    let failed = calls.clone();
    Ok(upgrade
        .max_message_size(MAX_MESSAGE_BYTES)
        .max_frame_size(MAX_MESSAGE_BYTES)
        .on_failed_upgrade(move |error| {
            tracing::warn!(%error, "a call connection could not be upgraded");
            tokio::spawn(async move { end(&failed, user, id).await });
        })
        .on_upgrade(move |socket| {
            let call = Connected { calls, user, id };
            run(
                socket,
                call,
                CallSession::new(ports, setup),
                closed,
                liveness,
            )
        }))
}

/// The call a connection belongs to.
struct Connected {
    calls: Arc<CallService>,
    user: UserId,
    id: CallId,
}

async fn end(calls: &CallService, user: UserId, id: CallId) {
    // The stale pass closes what this leaves open.
    if let Err(error) = calls.end(user, id).await {
        tracing::warn!(call = %id, %error, "could not close a call");
    }
}

async fn run(
    socket: WebSocket,
    call: Connected,
    session: CallSession,
    closed: CallClosed,
    liveness: CallLiveness,
) {
    let (mut sink, mut stream) = socket.split();
    let (input, inbound) = mpsc::channel(CHANNEL_EVENTS);
    let (outbound, events) = mpsc::channel(CHANNEL_EVENTS);
    let session = async {
        // The session logs its own failure and tells the app about it.
        let _ = session.run(inbound, outbound).await;
        // The writer ends the connection once it has sent everything.
        pending::<()>().await;
    };
    let lifetime = Duration::from_secs(u64::from(MAX_CALL_SECONDS)) + LIFETIME_MARGIN;
    let expired = tokio::select! {
        () = session => false,
        () = read(&mut stream, input, liveness.idle_after) => false,
        () = write(&mut sink, events, closed, liveness.ping_every) => false,
        () = tokio::time::sleep(lifetime) => true,
    };
    if expired {
        let reason = Reason::TimeLimit;
        let _ = send(&mut sink, &ServerEvent::End { reason }).await;
    }
    // Before the socket closes, so the app finds the call already stored.
    end(&call.calls, call.user, call.id).await;
    let _ = timeout(CLOSE_TIMEOUT, async {
        if sink.close().await.is_ok() {
            // Unread frames would turn the close into a reset.
            while let Some(Ok(_)) = stream.next().await {}
        }
    })
    .await;
}

/// Returns when the app is gone: it hung up, or said nothing for
/// `idle_after`. Only the socket is timed, not a session slow to take what was
/// said.
async fn read(
    stream: &mut SplitStream<WebSocket>,
    input: mpsc::Sender<CallInput>,
    idle_after: Duration,
) {
    while let Ok(Some(Ok(message))) = timeout(idle_after, stream.next()).await {
        let event = match message {
            Message::Binary(audio) => CallInput::Utterance(audio.into()),
            Message::Text(text) => match ClientEvent::parse(&text) {
                Some(event) => event,
                None => continue,
            },
            Message::Close(_) => return,
            Message::Ping(_) | Message::Pong(_) => continue,
        };
        if input.send(event).await.is_err() {
            // The session is over and its last events are still being sent.
            pending::<()>().await;
        }
    }
}

/// Returns when the session has nothing more to say, the call was closed by
/// someone else or the app does not take what is sent.
async fn write(
    sink: &mut SplitSink<WebSocket, Message>,
    mut events: mpsc::Receiver<CallOutput>,
    mut closed: CallClosed,
    ping_every: Duration,
) {
    let mut pings = interval_at(Instant::now() + ping_every, ping_every);
    pings.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        // Between events only, so an audio header is never left without audio.
        let output = tokio::select! {
            biased;
            cause = &mut closed => {
                let reason = match cause {
                    Ok(CallCloseCause::App) => Reason::App,
                    Ok(CallCloseCause::Stale) | Err(_) => Reason::Error,
                };
                let _ = send(sink, &ServerEvent::End { reason }).await;
                return;
            }
            _ = pings.tick() => {
                if send_frame(sink, Message::Ping(Vec::new().into())).await.is_err() {
                    return;
                }
                continue;
            }
            output = events.recv() => output,
        };
        let Some(output) = output else {
            return;
        };
        if forward(sink, output).await.is_err() {
            return;
        }
    }
}

/// The connection is unusable.
struct Gone;

async fn forward(sink: &mut SplitSink<WebSocket, Message>, output: CallOutput) -> Result<(), Gone> {
    let (event, audio) = match output {
        CallOutput::TeacherAudio {
            turn,
            seq,
            duration_ms,
            audio,
        } => (
            ServerEvent::TeacherAudio {
                turn,
                seq,
                duration_ms,
            },
            Some(audio),
        ),
        CallOutput::TurnFailed { turn } => (ServerEvent::TurnFailed { turn }, None),
        CallOutput::TurnEnd { turn } => (ServerEvent::TurnEnd { turn }, None),
        CallOutput::ToolCall {
            id,
            name,
            arguments,
        } => (
            ServerEvent::ToolCall {
                id,
                name,
                arguments,
            },
            None,
        ),
        CallOutput::End { reason } => (
            ServerEvent::End {
                reason: reason.into(),
            },
            None,
        ),
    };
    send(sink, &event).await?;
    match audio {
        Some(audio) => send_frame(sink, Message::Binary(audio.into())).await,
        None => Ok(()),
    }
}

async fn send(sink: &mut SplitSink<WebSocket, Message>, event: &ServerEvent) -> Result<(), Gone> {
    // Invariant: plain fields and a JSON value always serialize.
    let text = serde_json::to_string(event).map_err(|_| Gone)?;
    send_frame(sink, Message::Text(text.into())).await
}

async fn send_frame(sink: &mut SplitSink<WebSocket, Message>, frame: Message) -> Result<(), Gone> {
    match timeout(WRITE_TIMEOUT, sink.send(frame)).await {
        Ok(Ok(())) => Ok(()),
        _ => Err(Gone),
    }
}

/// The text frames of the app. Types this version does not know, among them the
/// ones reserved for realtime, are ignored.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ClientEvent {
    PlaybackFinished { turn: u32 },
    ToolResult { id: String, result: String },
    AppMessage { text: String },
    End,
}

impl ClientEvent {
    /// Nothing of a frame that cannot be read is logged: it may hold what the
    /// learner wrote.
    fn parse(text: &str) -> Option<CallInput> {
        if text.len() > MAX_TEXT_BYTES {
            return None;
        }
        Some(match serde_json::from_str(text).ok()? {
            Self::PlaybackFinished { turn } => CallInput::PlaybackFinished { turn },
            Self::ToolResult { id, result } => CallInput::ToolResult { id, result },
            Self::AppMessage { text } => CallInput::AppMessage { text },
            Self::End => CallInput::End,
        })
    }
}

/// The text frames of the backend.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ServerEvent {
    TeacherAudio {
        turn: u32,
        seq: u32,
        duration_ms: u32,
    },
    TurnFailed {
        turn: u32,
    },
    TurnEnd {
        turn: u32,
    },
    ToolCall {
        id: String,
        name: String,
        arguments: Value,
    },
    End {
        reason: Reason,
    },
}

#[derive(Serialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Reason {
    Teacher,
    TimeLimit,
    App,
    Error,
}

impl From<CallEndReason> for Reason {
    fn from(reason: CallEndReason) -> Self {
        match reason {
            CallEndReason::Teacher => Self::Teacher,
            CallEndReason::TimeLimit => Self::TimeLimit,
            CallEndReason::App => Self::App,
            CallEndReason::Error => Self::Error,
        }
    }
}
