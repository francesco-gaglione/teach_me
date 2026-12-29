//! The bookkeeping of a voice call: start, connection, end. The backend
//! measures the duration itself, from the moment the connection opened, and a
//! call is closed once.

use std::sync::Arc;

use domain::{
    Call, CallId, CallRepository, Clock, IdGenerator, LessonId, LessonRepository, TopicRepository,
    UserId, minutes_from_seconds,
};
use time::OffsetDateTime;

use crate::audio::ClipCache;
use crate::call_lesson::call_lesson_text;
use crate::call_live::{CallCloseCause, CallClosed, LiveCalls};
use crate::call_prompts::{CallPrompt, CallPrompts};
use crate::call_session::CallSetup;
use crate::error::{AppError, ConflictReason};
use crate::llm_keys::LlmKeys;
use crate::prompts::TeacherPrompts;

/// The longest a call may last, in seconds.
pub const MAX_CALL_SECONDS: u32 = 1800;

/// A call still open this long after its start was never ended by the app (the
/// limit plus a margin).
pub const STALE_AFTER: time::Duration = time::Duration::minutes(35);

/// A call connects only this long after its start, so that a connected call
/// stays inside the window of the stale sweep.
pub const CONNECT_WITHIN: time::Duration = time::Duration::minutes(5);

/// What `POST /calls/{id}/end` answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallEnded {
    pub call_id: CallId,
    pub duration_seconds: u32,
    /// Includes this call.
    pub minutes_used_this_month: u64,
    pub monthly_threshold_minutes: u32,
    pub over_threshold: bool,
}

/// What `POST /lessons/{id}/call` answers. The prompt stays in the backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallStarted {
    pub call_id: CallId,
    pub started_at: OffsetDateTime,
    pub max_duration_seconds: u32,
    /// Before this call.
    pub minutes_used_this_month: u64,
    pub monthly_threshold_minutes: u32,
    pub over_threshold: bool,
}

/// What `GET /calls/availability` answers when the feature is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallAvailability {
    pub minutes_used_this_month: u64,
    pub monthly_threshold_minutes: u32,
    pub over_threshold: bool,
}

pub struct CallService {
    calls: Arc<dyn CallRepository>,
    lessons: Arc<dyn LessonRepository>,
    topics: Arc<dyn TopicRepository>,
    keys: Arc<LlmKeys>,
    /// Prompts of the started calls, for their sessions.
    session_prompts: CallPrompts,
    /// The calls with an open connection.
    live: LiveCalls,
    /// The read-aloud cache, which owns the monthly TTS character budget.
    speech: Arc<ClipCache>,
    ids: Arc<dyn IdGenerator>,
    prompts: TeacherPrompts,
    clock: Arc<dyn Clock>,
    monthly_threshold_minutes: u32,
}

impl CallService {
    #[must_use]
    #[allow(clippy::too_many_arguments)] // ports of one use case, wired once
    pub fn new(
        calls: Arc<dyn CallRepository>,
        lessons: Arc<dyn LessonRepository>,
        topics: Arc<dyn TopicRepository>,
        keys: Arc<LlmKeys>,
        speech: Arc<ClipCache>,
        ids: Arc<dyn IdGenerator>,
        clock: Arc<dyn Clock>,
        monthly_threshold_minutes: u32,
    ) -> Self {
        Self {
            calls,
            lessons,
            topics,
            keys,
            session_prompts: CallPrompts::default(),
            live: LiveCalls::default(),
            speech,
            ids,
            prompts: TeacherPrompts::embedded(),
            clock,
            monthly_threshold_minutes,
        }
    }

    /// Whole minutes of the user's closed calls of the current UTC month.
    async fn minutes_this_month(&self, user: UserId) -> Result<u64, AppError> {
        let month = self.calls.month_seconds(user, self.clock.now()).await?;
        Ok(minutes_from_seconds(month))
    }

    fn over_threshold(&self, minutes: u64) -> bool {
        minutes >= u64::from(self.monthly_threshold_minutes)
    }

    /// Whether the monthly TTS character cap leaves no speech for a new call.
    /// Only new calls are refused: a running one is never cut.
    async fn speech_cap_reached(&self) -> Result<bool, AppError> {
        self.speech
            .cap_reached()
            .await
            .map_err(|e| AppError::Storage(Box::new(e)))
    }

    /// The month count and the threshold, for the warning the app shows
    /// before starting. `None` when no call can be offered.
    pub async fn availability(&self, user: UserId) -> Result<Option<CallAvailability>, AppError> {
        if self.speech_cap_reached().await? {
            return Ok(None);
        }
        let minutes = self.minutes_this_month(user).await?;
        Ok(Some(CallAvailability {
            minutes_used_this_month: minutes,
            monthly_threshold_minutes: self.monthly_threshold_minutes,
            over_threshold: self.over_threshold(minutes),
        }))
    }

    /// Starts a call on a lesson of the user: checks their LLM key, records
    /// the call and keeps its prompt for the session. Nothing is stored when
    /// any check fails. `None` when no call can be offered.
    pub async fn start(
        &self,
        user: UserId,
        lesson: LessonId,
    ) -> Result<Option<CallStarted>, AppError> {
        if self.speech_cap_reached().await? {
            return Ok(None);
        }
        let stored = self
            .lessons
            .get(user, lesson)
            .await?
            .ok_or(AppError::NotFound)?;
        let topic = self
            .topics
            .get(user, stored.lesson.topic_id)
            .await?
            .ok_or(AppError::NotFound)?;
        // The key itself is read again by the session, not held here.
        self.keys.require(user).await?;
        let language = topic.language;
        let system_prompt = self
            .prompts
            .render_session(language, &call_lesson_text(&stored.document))
            .map_err(|e| AppError::Storage(Box::new(e)))?;
        let started_at = self.clock.now();
        let minutes = self.minutes_this_month(user).await?;
        let call_id = CallId::new(self.ids.new_id());
        self.calls
            .create(&Call::start(call_id, user, lesson, started_at))
            .await?;
        self.session_prompts.insert(
            call_id,
            CallPrompt {
                user_id: user,
                lesson_id: lesson,
                language,
                system_prompt,
                started_at,
            },
        );
        Ok(Some(CallStarted {
            call_id,
            started_at,
            max_duration_seconds: MAX_CALL_SECONDS,
            minutes_used_this_month: minutes,
            monthly_threshold_minutes: self.monthly_threshold_minutes,
            over_threshold: self.over_threshold(minutes),
        }))
    }

    /// What the session of a started call runs on; `None` for an unknown or
    /// foreign call, and after a restart.
    #[must_use]
    pub fn session_prompt(&self, user: UserId, id: CallId) -> Option<CallPrompt> {
        self.session_prompts.get(user, id)
    }

    /// Records that the connection of a call opened: its duration is measured
    /// from here. A call takes one connection, within [`CONNECT_WITHIN`] of its
    /// start, so a closed, already connected or older one is a conflict.
    pub async fn mark_connected(&self, user: UserId, id: CallId) -> Result<(), AppError> {
        let now = self.clock.now();
        if self
            .calls
            .mark_connected(user, id, now, now - CONNECT_WITHIN)
            .await?
        {
            Ok(())
        } else {
            Err(AppError::Conflict(ConflictReason::CallNotConnectable))
        }
    }

    /// Takes the one connection of a call: what its session runs on, and the
    /// signal that someone else closed the call. An unknown or foreign call is
    /// `NotFound`; one that is closed, already connected, too old or whose
    /// prompt is gone (restart, or a newer call of the user) is a conflict.
    pub async fn connect(
        &self,
        user: UserId,
        id: CallId,
        saved_voice: Option<String>,
    ) -> Result<(CallSetup, CallClosed), AppError> {
        let not_connectable = || AppError::Conflict(ConflictReason::CallNotConnectable);
        let Some(prompt) = self.session_prompt(user, id) else {
            self.calls.get(user, id).await?.ok_or(AppError::NotFound)?;
            return Err(not_connectable());
        };
        let llm_key = self.keys.for_user(user).await?;
        // Registered before the call is marked, so an end racing with this
        // connection is not missed.
        let closed = self.live.register(id).ok_or_else(not_connectable)?;
        let mut claim = Claim {
            service: self,
            user,
            id,
            armed: true,
        };
        let marked = self.mark_connected(user, id).await;
        claim.armed = false;
        if let Err(error) = marked {
            self.live.forget(id);
            return Err(error);
        }
        let setup = CallSetup {
            user,
            llm_key,
            prompt: prompt.system_prompt,
            language: prompt.language,
            saved_voice,
        };
        Ok((setup, closed))
    }

    /// Closes the call, on the app's end request or when its connection
    /// closes. Idempotent: a closed call answers with its stored values.
    pub async fn end(&self, user: UserId, id: CallId) -> Result<CallEnded, AppError> {
        let call = self.calls.get(user, id).await?.ok_or(AppError::NotFound)?;
        let stored = if let (Some(_), Some(seconds)) = (call.ended_at, call.duration_seconds) {
            seconds
        } else {
            let now = self.clock.now();
            let seconds = measured_seconds(call.connected_at, now);
            if self.calls.close(user, id, now, seconds).await? {
                seconds
            } else {
                // A concurrent end won the race: answer with what it stored.
                self.calls
                    .get(user, id)
                    .await?
                    .and_then(|c| c.duration_seconds)
                    .ok_or(AppError::NotFound)?
            }
        };
        self.session_prompts.remove(id);
        self.live.close(id, CallCloseCause::App);
        let minutes = self.minutes_this_month(user).await?;
        Ok(CallEnded {
            call_id: id,
            duration_seconds: stored,
            minutes_used_this_month: minutes,
            monthly_threshold_minutes: self.monthly_threshold_minutes,
            over_threshold: self.over_threshold(minutes),
        })
    }

    /// Closes the calls that were never ended, [`STALE_AFTER`] past their
    /// start, and returns how many this pass closed. One call failing does not
    /// stop the others.
    pub async fn close_stale(&self) -> Result<usize, AppError> {
        let now = self.clock.now();
        let open = self.calls.open_started_before(now - STALE_AFTER).await?;
        let mut closed = 0;
        for call in open {
            let seconds = measured_seconds(call.connected_at, now);
            match self.calls.close(call.user_id, call.id, now, seconds).await {
                Ok(newly_closed) => {
                    // `false`: the app ended it meanwhile.
                    closed += usize::from(newly_closed);
                    self.session_prompts.remove(call.id);
                    self.live.close(call.id, CallCloseCause::Stale);
                }
                Err(error) => {
                    tracing::warn!(call = %call.id, %error, "could not close a stale call");
                }
            }
        }
        Ok(closed)
    }
}

/// Holds the slot of a connection while the call is being marked. A connect
/// given up meanwhile (request timeout, client gone) frees the slot and closes
/// the call if the mark got through, since nothing will ever run it.
struct Claim<'a> {
    service: &'a CallService,
    user: UserId,
    id: CallId,
    armed: bool,
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        self.service.live.forget(self.id);
        // Without a runtime the stale pass is what closes the call.
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let calls = self.service.calls.clone();
        let now = self.service.clock.now();
        let (user, id) = (self.user, self.id);
        runtime.spawn(async move {
            let closed = match calls.get(user, id).await {
                Ok(Some(call)) if call.connected_at.is_some() && call.is_open() => {
                    let seconds = measured_seconds(call.connected_at, now);
                    calls.close(user, id, now, seconds).await.map(drop)
                }
                other => other.map(drop),
            };
            if let Err(error) = closed {
                tracing::warn!(call = %id, %error, "could not close an abandoned connection");
            }
        });
    }
}

/// Time since the connection opened, between 0 and the call limit: 0 for a
/// call that never connected, and a clock that went back must not store a
/// negative.
fn measured_seconds(connected_at: Option<OffsetDateTime>, now: OffsetDateTime) -> u32 {
    let Some(connected_at) = connected_at else {
        return 0;
    };
    let elapsed = (now - connected_at).whole_seconds();
    u32::try_from(elapsed.clamp(0, i64::from(MAX_CALL_SECONDS))).unwrap_or(MAX_CALL_SECONDS)
}
