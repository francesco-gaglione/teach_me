//! Closes the calls the app never ended (`calls.md` §4.3): a first pass soon
//! after the start, then one every few minutes.

use std::sync::Arc;
use std::time::Duration;

use application::CallService;

/// Wait between passes.
pub const CLOSE_EVERY: Duration = Duration::from_secs(300);
/// Wait before the first pass, so it never delays the start.
pub const FIRST_PASS_AFTER: Duration = Duration::from_secs(10);

pub struct CallCloser {
    calls: Arc<CallService>,
    first_pass_after: Duration,
    every: Duration,
}

impl CallCloser {
    #[must_use]
    pub fn new(calls: Arc<CallService>) -> Self {
        Self {
            calls,
            first_pass_after: FIRST_PASS_AFTER,
            every: CLOSE_EVERY,
        }
    }

    /// Other waits, for tests.
    #[must_use]
    pub fn with_intervals(mut self, first_pass_after: Duration, every: Duration) -> Self {
        self.first_pass_after = first_pass_after;
        self.every = every;
        self
    }

    /// One pass; how many calls it closed. A failure is logged and the next
    /// pass tries again.
    pub async fn close_once(&self) -> usize {
        match self.calls.close_stale().await {
            Ok(0) => 0,
            Ok(closed) => {
                tracing::info!(closed, "closed stale calls");
                closed
            }
            Err(error) => {
                tracing::warn!(%error, "could not close stale calls");
                0
            }
        }
    }

    /// Runs until aborted.
    pub async fn run(self) {
        tokio::time::sleep(self.first_pass_after).await;
        loop {
            self.close_once().await;
            tokio::time::sleep(self.every).await;
        }
    }
}
