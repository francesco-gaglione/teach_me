//! SQLite adapter for the monthly count of characters spoken by an external
//! engine (ADR 0025 §5, migration 0041).

use async_trait::async_trait;
use domain::{RepositoryError, TtsUsage};
use sqlx::SqlitePool;

use crate::repositories::{constraint, storage};

#[derive(Clone)]
pub struct SqliteTtsUsage {
    pool: SqlitePool,
}

impl SqliteTtsUsage {
    #[must_use]
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl TtsUsage for SqliteTtsUsage {
    async fn chars_used(&self, month: &str) -> Result<u64, RepositoryError> {
        let row: Option<(i64,)> = sqlx::query_as("SELECT chars FROM tts_usage WHERE month = ?")
            .bind(month)
            .fetch_optional(&self.pool)
            .await
            .map_err(storage)?;
        Ok(row.map_or(0, |(n,)| u64::try_from(n).unwrap_or(0)))
    }

    async fn add_chars(&self, month: &str, chars: u64) -> Result<(), RepositoryError> {
        // Saturates instead of failing: a count past i64::MAX is nonsense.
        let chars = i64::try_from(chars).unwrap_or(i64::MAX);
        sqlx::query(
            "INSERT INTO tts_usage (month, chars) VALUES (?, ?) \
             ON CONFLICT (month) DO UPDATE SET chars = MIN(chars + excluded.chars, 9223372036854775807)",
        )
        .bind(month)
        .bind(chars)
        .execute(&self.pool)
        .await
        .map_err(constraint)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sqlite::{connect, migrate};

    async fn usage() -> SqliteTtsUsage {
        let pool = connect("sqlite::memory:").await.unwrap();
        migrate(&pool).await.unwrap();
        SqliteTtsUsage::new(pool)
    }

    #[tokio::test]
    async fn characters_add_up_within_a_month_and_months_are_separate() {
        let u = usage().await;
        assert_eq!(u.chars_used("2026-12").await.unwrap(), 0);
        u.add_chars("2026-12", 40).await.unwrap();
        u.add_chars("2026-12", 2).await.unwrap();
        u.add_chars("2027-01", 7).await.unwrap();
        assert_eq!(u.chars_used("2026-12").await.unwrap(), 42);
        assert_eq!(u.chars_used("2027-01").await.unwrap(), 7);
    }

    #[tokio::test]
    async fn the_count_saturates_instead_of_failing() {
        let u = usage().await;
        u.add_chars("2026-12", u64::MAX).await.unwrap();
        u.add_chars("2026-12", 10).await.unwrap();
        assert_eq!(u.chars_used("2026-12").await.unwrap(), i64::MAX as u64);
    }
}
