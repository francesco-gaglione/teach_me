//! The calls with an open connection, so that whatever closes a call (the end
//! request, the stale sweep) also stops the session running it.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use domain::CallId;
use tokio::sync::oneshot;

/// Who closed a connected call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallCloseCause {
    /// The end request of the app.
    App,
    /// The pass over the calls that were never ended.
    Stale,
}

/// Resolves when the call is closed by someone.
pub type CallClosed = oneshot::Receiver<CallCloseCause>;

/// Process state of the single binary, like the registry of the prompts.
#[derive(Default)]
pub(crate) struct LiveCalls(Mutex<HashMap<CallId, oneshot::Sender<CallCloseCause>>>);

impl LiveCalls {
    /// `None` when the call already has a connection.
    pub(crate) fn register(&self, id: CallId) -> Option<CallClosed> {
        let (sender, closed) = oneshot::channel();
        // A poisoned lock still holds a usable map: every write is one call.
        let mut map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if map.contains_key(&id) {
            return None;
        }
        map.insert(id, sender);
        Some(closed)
    }

    pub(crate) fn forget(&self, id: CallId) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
    }

    pub(crate) fn close(&self, id: CallId, cause: CallCloseCause) {
        let sender = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
        if let Some(sender) = sender {
            // The connection may already be gone.
            let _ = sender.send(cause);
        }
    }
}
