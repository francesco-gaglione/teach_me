//! Keeps the `ElevenLabs` voice list of the read-aloud feature up to date
//! (ADR 0025 §3): fetched in the background at startup, retried until the
//! success (also after a failed refresh), then refreshed once a day.
//!
//! `GET /tts/voices` never waits on this task: it reads the list the engine
//! holds in memory, which is empty (the engine is not offered) until the
//! first fetch lands.

use std::sync::Arc;
use std::time::Duration;

use application::AudioPreparer;
use async_trait::async_trait;
use domain::Voice;
use infrastructure::{ElevenLabsVoiceListError, ElevenLabsVoiceLister};

/// Wait after a failed attempt, whether or not an earlier one succeeded.
pub const RETRY_EVERY: Duration = Duration::from_secs(60);
/// Wait between refreshes once a list has been fetched.
pub const REFRESH_EVERY: Duration = Duration::from_hours(24);

/// Where the voices come from. A port of this task only: the adapter is
/// `ElevenLabsVoiceLister`, tests use a script.
#[async_trait]
pub trait VoiceSource: Send + Sync {
    /// The voices to offer now. The error is a short, static kind, safe to
    /// log: it never carries the key, a URL or a response body.
    async fn fetch(&self) -> Result<Vec<Voice>, &'static str>;
}

#[async_trait]
impl VoiceSource for ElevenLabsVoiceLister {
    async fn fetch(&self) -> Result<Vec<Voice>, &'static str> {
        self.list_italian().await.map_err(|e| match e {
            ElevenLabsVoiceListError::InvalidUrl => "invalid_url",
            ElevenLabsVoiceListError::InvalidKey => "invalid_key",
            ElevenLabsVoiceListError::Client(_) => "client",
            ElevenLabsVoiceListError::Network(_) => "network",
            ElevenLabsVoiceListError::Status(401 | 403) => "unauthorized",
            ElevenLabsVoiceListError::Status(429) => "rate_limited",
            ElevenLabsVoiceListError::Status(_) => "status",
            ElevenLabsVoiceListError::BadResponse => "bad_response",
        })
    }
}

pub struct VoiceRefresher {
    source: Arc<dyn VoiceSource>,
    audio: Arc<AudioPreparer>,
    retry_every: Duration,
    refresh_every: Duration,
}

impl VoiceRefresher {
    #[must_use]
    pub fn new(source: Arc<dyn VoiceSource>, audio: Arc<AudioPreparer>) -> Self {
        Self {
            source,
            audio,
            retry_every: RETRY_EVERY,
            refresh_every: REFRESH_EVERY,
        }
    }

    /// Other intervals, for tests.
    #[must_use]
    pub fn with_intervals(mut self, retry_every: Duration, refresh_every: Duration) -> Self {
        self.retry_every = retry_every;
        self.refresh_every = refresh_every;
        self
    }

    /// One attempt; whether it succeeded. A failure keeps the last good list
    /// (it is never replaced by an empty one because of an error), while an
    /// answer with no Italian voice does empty it.
    pub async fn refresh_once(&self) -> bool {
        match self.source.fetch().await {
            Ok(voices) => {
                let count = voices.len();
                // The list is replaced even if queueing the samples fails.
                if let Err(error) = self.audio.set_external_voices(voices).await {
                    tracing::warn!(%error, "could not queue the ElevenLabs voice samples");
                }
                if count == 0 {
                    // The account has no voice marked as Italian: the engine is
                    // off until one is added, so say it where the owner looks.
                    tracing::warn!(
                        "ElevenLabs voice list has no Italian voice: read-aloud engine off"
                    );
                } else {
                    tracing::info!(voices = count, "ElevenLabs voice list updated");
                }
                true
            }
            Err(kind) => {
                tracing::warn!(failure = kind, "could not fetch the ElevenLabs voice list");
                false
            }
        }
    }

    /// Runs until aborted.
    pub async fn run(self) {
        loop {
            // The wait depends on this attempt alone: a failed refresh is
            // retried soon, even after an earlier success.
            let ok = self.refresh_once().await;
            tokio::time::sleep(if ok {
                self.refresh_every
            } else {
                self.retry_every
            })
            .await;
        }
    }
}
