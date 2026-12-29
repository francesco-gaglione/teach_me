use async_trait::async_trait;
use time::OffsetDateTime;

use super::RepositoryError;
use crate::call::Call;
use crate::ids::{CallId, UserId};

/// Bookkeeping of voice calls (ADR 0026 §8, §11).
///
/// Every method is scoped to `user`: a call that is not the user's behaves
/// as if it did not exist.
#[async_trait]
pub trait CallRepository: Send + Sync {
    /// Records the start of a call. [`RepositoryError::MissingParent`] when
    /// the lesson does not exist; [`RepositoryError::Duplicate`] when the id
    /// is taken.
    async fn create(&self, call: &Call) -> Result<(), RepositoryError>;
    async fn get(&self, user: UserId, id: CallId) -> Result<Option<Call>, RepositoryError>;
    /// Records that the connection of an open call opened. Returns `false`,
    /// changing nothing, when the call is closed, already connected or started
    /// before `not_before`, so two concurrent connections never both get
    /// `true`.
    /// [`RepositoryError::NotFound`] when the call is not the user's.
    async fn mark_connected(
        &self,
        user: UserId,
        id: CallId,
        at: OffsetDateTime,
        not_before: OffsetDateTime,
    ) -> Result<bool, RepositoryError>;
    /// Closes an open call.
    /// Returns `true` when this call closed it and
    /// `false` when it was already closed (nothing is changed then), so a
    /// repeated end never counts the minutes twice.
    /// [`RepositoryError::NotFound`] when the call is not the user's.
    async fn close(
        &self,
        user: UserId,
        id: CallId,
        ended_at: OffsetDateTime,
        duration_seconds: u32,
    ) -> Result<bool, RepositoryError>;
    /// Open calls that started at or before `cutoff`, of every user: the
    /// periodic closing of calls nobody ended. The only
    /// method not scoped to a user.
    async fn open_started_before(
        &self,
        cutoff: OffsetDateTime,
    ) -> Result<Vec<Call>, RepositoryError>;
    /// Seconds of the user's closed calls that started in the UTC calendar
    /// month of `now` (the caller reads it from the `Clock`). Open calls count
    /// 0. See [`crate::minutes_from_seconds`] for the minutes.
    async fn month_seconds(
        &self,
        user: UserId,
        now: OffsetDateTime,
    ) -> Result<u64, RepositoryError>;
}
