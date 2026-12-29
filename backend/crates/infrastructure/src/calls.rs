//! SQLite adapter for voice-call bookkeeping (migrations 0043 and 0044).

use async_trait::async_trait;
use domain::{Call, CallId, CallRepository, LessonId, RepositoryError, UserId};
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqlitePool};
use time::{Date, Month, OffsetDateTime, Time};

use crate::repositories::{constraint, corrupt, format_ts, parse_id, parse_ts, storage};

#[derive(Clone)]
pub struct SqliteCallRepository {
    pool: SqlitePool,
}

impl SqliteCallRepository {
    #[must_use]
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

/// First instant of the UTC month of `at` and of the next one. Timestamps are
/// stored as fixed-width UTC text, so comparing the text compares the time.
fn month_bounds(at: OffsetDateTime) -> Option<(OffsetDateTime, OffsetDateTime)> {
    let at = at.to_offset(time::UtcOffset::UTC);
    let first = Date::from_calendar_date(at.year(), at.month(), 1).ok()?;
    let (year, month) = match at.month() {
        Month::December => (at.year() + 1, Month::January),
        m => (at.year(), m.next()),
    };
    let next = Date::from_calendar_date(year, month, 1).ok()?;
    let start = |d: Date| d.with_time(Time::MIDNIGHT).assume_utc();
    Some((start(first), start(next)))
}

fn row_to_call(row: &SqliteRow) -> Result<Call, RepositoryError> {
    let raw: String = row.try_get("id").map_err(storage)?;
    let id = CallId::new(parse_id(&raw)?);
    let user: String = row.try_get("user_id").map_err(storage)?;
    let lesson: Option<String> = row.try_get("lesson_id").map_err(storage)?;
    let started: String = row.try_get("started_at").map_err(storage)?;
    let ended: Option<String> = row.try_get("ended_at").map_err(storage)?;
    let connected: Option<String> = row.try_get("connected_at").map_err(storage)?;
    let duration: Option<i64> = row.try_get("duration_seconds").map_err(storage)?;
    Ok(Call {
        id,
        user_id: UserId::new(parse_id(&user)?),
        lesson_id: lesson
            .as_deref()
            .map(|l| parse_id(l).map(LessonId::new))
            .transpose()?,
        started_at: parse_ts(&started)?,
        ended_at: ended.as_deref().map(parse_ts).transpose()?,
        connected_at: connected.as_deref().map(parse_ts).transpose()?,
        duration_seconds: duration
            .map(|d| u32::try_from(d).map_err(|_| corrupt("call duration", &raw)))
            .transpose()?,
    })
}

#[async_trait]
impl CallRepository for SqliteCallRepository {
    async fn create(&self, call: &Call) -> Result<(), RepositoryError> {
        sqlx::query(
            "INSERT INTO calls (id, user_id, lesson_id, started_at, ended_at, connected_at, duration_seconds) \
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(call.id.to_string())
        .bind(call.user_id.to_string())
        .bind(call.lesson_id.map(|l| l.to_string()))
        .bind(format_ts(call.started_at))
        .bind(call.ended_at.map(format_ts))
        .bind(call.connected_at.map(format_ts))
        .bind(call.duration_seconds.map(i64::from))
        .execute(&self.pool)
        .await
        .map_err(constraint)?;
        Ok(())
    }

    async fn get(&self, user: UserId, id: CallId) -> Result<Option<Call>, RepositoryError> {
        sqlx::query("SELECT * FROM calls WHERE id = ? AND user_id = ?")
            .bind(id.to_string())
            .bind(user.to_string())
            .fetch_optional(&self.pool)
            .await
            .map_err(storage)?
            .as_ref()
            .map(row_to_call)
            .transpose()
    }

    async fn mark_connected(
        &self,
        user: UserId,
        id: CallId,
        at: OffsetDateTime,
        not_before: OffsetDateTime,
    ) -> Result<bool, RepositoryError> {
        // The `IS NULL` guards make this atomic: one connection per call.
        let changed = sqlx::query(
            "UPDATE calls SET connected_at = ? \
             WHERE id = ? AND user_id = ? AND connected_at IS NULL AND ended_at IS NULL \
             AND started_at >= ?",
        )
        .bind(format_ts(at))
        .bind(id.to_string())
        .bind(user.to_string())
        .bind(format_ts(not_before))
        .execute(&self.pool)
        .await
        .map_err(storage)?
        .rows_affected();
        if changed > 0 {
            return Ok(true);
        }
        self.get(user, id)
            .await?
            .map(|_| false)
            .ok_or(RepositoryError::NotFound)
    }

    async fn close(
        &self,
        user: UserId,
        id: CallId,
        ended_at: OffsetDateTime,
        duration_seconds: u32,
    ) -> Result<bool, RepositoryError> {
        // The `ended_at IS NULL` guard makes the close atomic: of two
        // concurrent ends, only one changes the row.
        let changed = sqlx::query(
            "UPDATE calls SET ended_at = ?, duration_seconds = ? \
             WHERE id = ? AND user_id = ? AND ended_at IS NULL",
        )
        .bind(format_ts(ended_at))
        .bind(i64::from(duration_seconds))
        .bind(id.to_string())
        .bind(user.to_string())
        .execute(&self.pool)
        .await
        .map_err(storage)?
        .rows_affected();
        if changed > 0 {
            return Ok(true);
        }
        // Nothing changed: already closed, or not the user's call.
        self.get(user, id)
            .await?
            .map(|_| false)
            .ok_or(RepositoryError::NotFound)
    }

    async fn open_started_before(
        &self,
        cutoff: OffsetDateTime,
    ) -> Result<Vec<Call>, RepositoryError> {
        // Timestamps are fixed-width UTC text, so the text order is the time order.
        sqlx::query(
            "SELECT * FROM calls WHERE ended_at IS NULL AND started_at <= ? ORDER BY started_at",
        )
        .bind(format_ts(cutoff))
        .fetch_all(&self.pool)
        .await
        .map_err(storage)?
        .iter()
        .map(row_to_call)
        .collect()
    }

    async fn month_seconds(
        &self,
        user: UserId,
        now: OffsetDateTime,
    ) -> Result<u64, RepositoryError> {
        let (start, end) =
            month_bounds(now).ok_or_else(|| corrupt("month of the clock", "unknown"))?;
        let (sum,): (i64,) = sqlx::query_as(
            "SELECT COALESCE(SUM(duration_seconds), 0) FROM calls \
             WHERE user_id = ? AND ended_at IS NOT NULL AND started_at >= ? AND started_at < ?",
        )
        .bind(user.to_string())
        .bind(format_ts(start))
        .bind(format_ts(end))
        .fetch_one(&self.pool)
        .await
        .map_err(storage)?;
        Ok(u64::try_from(sum).unwrap_or(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sqlite::{connect, migrate};
    use time::macros::datetime;
    use uuid::Uuid;

    const ALICE: UserId = UserId::OWNER;
    const T0: OffsetDateTime = datetime!(2026-12-05 10:00:00 UTC);
    const LESSON: &str = "00000000-0000-0000-0000-0000000000b1";

    // Bob is `bob()`; the lesson is `LESSON`.
    const SEED: [&str; 4] = [
        "INSERT INTO users (id, username, display_name, created_at) \
         VALUES ('00000000-0000-0000-0000-000000000b0b', 'bob', 'Bob', '2026-11-09T09:00:00.000Z')",
        "INSERT INTO folders (id, user_id, name, name_key, position, created_at, updated_at) \
         VALUES ('00000000-0000-0000-0000-00000000000f', '00000000-0000-7000-8000-000000000001', 'F', 'f', 0, '2026-11-09T09:00:00.000Z', '2026-11-09T09:00:00.000Z')",
        "INSERT INTO topics (id, user_id, folder_id, title, title_key, created_at, updated_at) \
         VALUES ('00000000-0000-0000-0000-0000000000a1', '00000000-0000-7000-8000-000000000001', '00000000-0000-0000-0000-00000000000f', 'Rust', 'rust', '2026-11-09T09:00:00.000Z', '2026-11-09T09:00:00.000Z')",
        "INSERT INTO lessons (id, topic_id, number, title, objective, estimated_minutes, \
         catalog_version, mission_version, document, plan, generation_job_id, created_at) \
         VALUES ('00000000-0000-0000-0000-0000000000b1', '00000000-0000-0000-0000-0000000000a1', 1, 'L', 'o', 5, 1, 1, '{}', '{}', 'job1', '2026-11-09T09:00:00.000Z')",
    ];

    fn bob() -> UserId {
        UserId::new(Uuid::from_u128(0xb0b))
    }

    fn cid(n: u128) -> CallId {
        CallId::new(Uuid::from_u128(n))
    }

    fn lesson() -> LessonId {
        LessonId::new(Uuid::parse_str(LESSON).unwrap())
    }

    async fn repo() -> SqliteCallRepository {
        let pool = connect("sqlite::memory:").await.unwrap();
        migrate(&pool).await.unwrap();
        for q in SEED {
            sqlx::query(q).execute(&pool).await.unwrap();
        }
        SqliteCallRepository::new(pool)
    }

    /// A call that started at `at` and, when `seconds` is given, is closed.
    async fn add(
        repo: &SqliteCallRepository,
        n: u128,
        user: UserId,
        at: OffsetDateTime,
        seconds: Option<u32>,
    ) {
        repo.create(&Call::start(cid(n), user, lesson(), at))
            .await
            .unwrap();
        if let Some(s) = seconds {
            assert!(
                repo.close(user, cid(n), at + time::Duration::seconds(s.into()), s)
                    .await
                    .unwrap()
            );
        }
    }

    #[tokio::test]
    async fn a_call_is_recorded_open_and_then_closed() {
        let repo = repo().await;
        let call = Call::start(cid(1), ALICE, lesson(), T0);
        repo.create(&call).await.unwrap();
        assert_eq!(repo.get(ALICE, cid(1)).await.unwrap(), Some(call.clone()));
        assert!(call.is_open());

        let end = T0 + time::Duration::seconds(90);
        assert!(repo.close(ALICE, cid(1), end, 90).await.unwrap());
        let stored = repo.get(ALICE, cid(1)).await.unwrap().unwrap();
        assert_eq!(stored.ended_at, Some(end));
        assert_eq!(stored.duration_seconds, Some(90));
        assert!(!stored.is_open());
    }

    #[tokio::test]
    async fn only_the_first_connection_of_an_open_call_is_recorded() {
        let repo = repo().await;
        add(&repo, 1, ALICE, T0, None).await;
        assert!(repo.mark_connected(ALICE, cid(1), T0, T0).await.unwrap());
        let later = T0 + time::Duration::seconds(5);
        assert!(!repo.mark_connected(ALICE, cid(1), later, T0).await.unwrap());
        let stored = repo.get(ALICE, cid(1)).await.unwrap().unwrap();
        assert_eq!(stored.connected_at, Some(T0));

        add(&repo, 2, ALICE, T0, Some(0)).await;
        assert!(!repo.mark_connected(ALICE, cid(2), later, T0).await.unwrap());
        for (user, id) in [(bob(), cid(1)), (ALICE, cid(9))] {
            let err = repo.mark_connected(user, id, T0, T0).await.unwrap_err();
            assert!(matches!(err, RepositoryError::NotFound), "{err:?}");
        }
    }

    #[tokio::test]
    async fn a_call_started_before_the_limit_is_not_connected() {
        let repo = repo().await;
        add(&repo, 1, ALICE, T0, None).await;
        let at = T0 + time::Duration::minutes(6);
        let just_after = T0 + time::Duration::milliseconds(1);
        assert!(
            !repo
                .mark_connected(ALICE, cid(1), at, just_after)
                .await
                .unwrap()
        );
        let stored = repo.get(ALICE, cid(1)).await.unwrap().unwrap();
        assert_eq!(stored.connected_at, None);
        // The limit itself is still in time.
        assert!(repo.mark_connected(ALICE, cid(1), at, T0).await.unwrap());
    }

    #[tokio::test]
    async fn closing_twice_changes_nothing_and_says_so() {
        let repo = repo().await;
        add(&repo, 1, ALICE, T0, Some(120)).await;
        let before = repo.get(ALICE, cid(1)).await.unwrap();
        let later = T0 + time::Duration::hours(1);
        assert!(!repo.close(ALICE, cid(1), later, 999).await.unwrap());
        assert_eq!(repo.get(ALICE, cid(1)).await.unwrap(), before);
        assert_eq!(repo.month_seconds(ALICE, T0).await.unwrap(), 120);
    }

    #[tokio::test]
    async fn another_users_call_and_an_unknown_one_are_not_found() {
        let repo = repo().await;
        add(&repo, 1, ALICE, T0, None).await;
        assert_eq!(repo.get(bob(), cid(1)).await.unwrap(), None);
        for (user, id) in [(bob(), cid(1)), (ALICE, cid(9))] {
            let err = repo.close(user, id, T0, 5).await.unwrap_err();
            assert!(matches!(err, RepositoryError::NotFound), "{err:?}");
        }
        assert!(repo.get(ALICE, cid(1)).await.unwrap().unwrap().is_open());
    }

    #[tokio::test]
    async fn deleting_the_lesson_keeps_the_call_and_its_minutes() {
        let repo = repo().await;
        add(&repo, 1, ALICE, T0, Some(100)).await;
        sqlx::query("DELETE FROM lessons WHERE id = ?")
            .bind(LESSON)
            .execute(&repo.pool)
            .await
            .unwrap();
        let call = repo.get(ALICE, cid(1)).await.unwrap().unwrap();
        assert_eq!(call.lesson_id, None);
        assert_eq!(call.duration_seconds, Some(100));
        assert_eq!(repo.month_seconds(ALICE, T0).await.unwrap(), 100);
    }

    #[tokio::test]
    async fn an_unknown_lesson_or_a_taken_id_is_refused() {
        let repo = repo().await;
        let ghost = LessonId::new(Uuid::from_u128(7));
        let err = repo
            .create(&Call::start(cid(1), ALICE, ghost, T0))
            .await
            .unwrap_err();
        assert!(matches!(err, RepositoryError::MissingParent), "{err:?}");
        add(&repo, 2, ALICE, T0, None).await;
        let err = repo
            .create(&Call::start(cid(2), ALICE, lesson(), T0))
            .await
            .unwrap_err();
        assert!(matches!(err, RepositoryError::Duplicate), "{err:?}");
    }

    #[tokio::test]
    async fn the_month_sum_covers_the_utc_month_of_now_only() {
        let repo = repo().await;
        // Dec 2026 edges, one call in November and one in January.
        add(
            &repo,
            1,
            ALICE,
            datetime!(2026-11-30 23:59:59 UTC),
            Some(1000),
        )
        .await;
        add(
            &repo,
            2,
            ALICE,
            datetime!(2026-12-01 00:00:00 UTC),
            Some(60),
        )
        .await;
        add(
            &repo,
            3,
            ALICE,
            datetime!(2026-12-31 23:59:59 UTC),
            Some(30),
        )
        .await;
        add(
            &repo,
            4,
            ALICE,
            datetime!(2027-01-01 00:00:00 UTC),
            Some(500),
        )
        .await;
        let december = datetime!(2026-12-15 12:00:00 UTC);
        assert_eq!(repo.month_seconds(ALICE, december).await.unwrap(), 90);
        // A clock in another offset is read in UTC: 00:30 on Jan 1 at +01:00 is still December.
        let offset = datetime!(2027-01-01 00:30:00 +1);
        assert_eq!(repo.month_seconds(ALICE, offset).await.unwrap(), 90);
        assert_eq!(
            repo.month_seconds(ALICE, datetime!(2027-01-10 00:00:00 UTC))
                .await
                .unwrap(),
            500
        );
    }

    #[tokio::test]
    async fn open_calls_started_before_the_cutoff_are_listed_for_every_user() {
        let repo = repo().await;
        let cutoff = T0 + time::Duration::minutes(35);
        add(&repo, 1, ALICE, T0, None).await;
        add(&repo, 2, bob(), T0 + time::Duration::minutes(1), None).await;
        add(&repo, 3, ALICE, cutoff, None).await; // on the cutoff: listed
        add(&repo, 4, ALICE, cutoff + time::Duration::seconds(1), None).await; // recent
        add(&repo, 5, ALICE, T0, Some(60)).await; // old but closed
        let ids: Vec<CallId> = repo
            .open_started_before(cutoff)
            .await
            .unwrap()
            .into_iter()
            .map(|c| c.id)
            .collect();
        assert_eq!(ids, vec![cid(1), cid(2), cid(3)]);
    }

    #[tokio::test]
    async fn open_calls_and_other_users_do_not_count() {
        let repo = repo().await;
        add(&repo, 1, ALICE, T0, Some(100)).await;
        add(&repo, 2, ALICE, T0, None).await;
        add(&repo, 3, bob(), T0, Some(4000)).await;
        assert_eq!(repo.month_seconds(ALICE, T0).await.unwrap(), 100);
        assert_eq!(repo.month_seconds(bob(), T0).await.unwrap(), 4000);
        assert_eq!(
            repo.month_seconds(UserId::new(Uuid::from_u128(5)), T0)
                .await
                .unwrap(),
            0
        );
    }
}
