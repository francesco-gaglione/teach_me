//! Pull-style streams for the ports that take or give data piece by piece, in
//! the shape of [`super::llm::LlmEventStream`] and without a streaming crate.

use async_trait::async_trait;

/// A stream of chunks. Dropping it abandons whatever produces them.
///
/// An input stream (audio or text going into a port) cannot signal a failure:
/// `None` only says that it is complete. A producer that has to abort drops the
/// operation that reads the stream, never ends the stream early, or a partial
/// input would be taken for the whole one. A stream that can fail carries
/// `Result` as its chunk.
#[async_trait]
pub trait Chunks<T: Send>: Send {
    /// `None` once the stream has ended.
    ///
    /// Implementations must be cancel-safe: dropping the returned future before
    /// it completes loses no chunk, so that a caller can wait on it in a
    /// `select!` (as barge-in will).
    async fn next(&mut self) -> Option<T>;
}

/// The stream of a single chunk: how a whole clip or text goes into a stream
/// port, and how an engine that answers all at once comes out of it.
pub struct OneChunk<T>(Option<T>);

impl<T: Send + 'static> OneChunk<T> {
    #[must_use]
    pub fn boxed(chunk: T) -> Box<dyn Chunks<T>> {
        Box::new(Self(Some(chunk)))
    }
}

#[async_trait]
impl<T: Send> Chunks<T> for OneChunk<T> {
    async fn next(&mut self) -> Option<T> {
        self.0.take()
    }
}

/// Helpers for the tests of the ports: no async runtime in the domain.
#[cfg(test)]
pub(crate) mod testing {
    use std::collections::VecDeque;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use super::*;

    struct Queued<T>(VecDeque<T>);

    #[async_trait]
    impl<T: Send> Chunks<T> for Queued<T> {
        async fn next(&mut self) -> Option<T> {
            self.0.pop_front()
        }
    }

    pub(crate) fn queued<T: Send + 'static>(
        chunks: impl IntoIterator<Item = T>,
    ) -> Box<dyn Chunks<T>> {
        Box::new(Queued(chunks.into_iter().collect()))
    }

    /// For futures that never wait, as those over [`queued`] chunks.
    pub(crate) fn ready<F: Future>(future: F) -> F::Output {
        match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("the future had to wait"),
        }
    }
}
