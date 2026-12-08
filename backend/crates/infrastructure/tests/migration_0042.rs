//! Migration `0042` on a database at schema `0041` with queued audio: the
//! entries of external voices go (whatever their state), the others stay.

use infrastructure::sqlite;
use sqlx::Row;

#[tokio::test]
async fn only_the_queue_entries_of_external_voices_are_deleted() {
    // One connection, so the pragma below holds for every statement.
    let pool = sqlite::connect("sqlite::memory:").await.unwrap();
    let mut m = sqlx::migrate!("../../migrations");
    let all = m.migrations.clone().into_owned();
    m.migrations = all.iter().filter(|x| x.version <= 41).cloned().collect();
    m.run(&pool).await.unwrap();
    // The entries point at lessons this test does not insert.
    sqlx::query("PRAGMA foreign_keys = OFF")
        .execute(&pool)
        .await
        .unwrap();
    for (voice, block, state) in [
        ("vivian", "p1", "queued"),
        ("vivian", "p2", "failed"),
        ("elevenlabs.abc", "p1", "queued"),
        ("elevenlabs.abc", "p2", "failed"),
        ("elevenlabs.def", "p3", "running"),
    ] {
        sqlx::query(
            "INSERT INTO audio_queue (lesson_id, voice, language, block_id, text, state) \
             VALUES ('l1', ?, 'it', ?, 't', ?)",
        )
        .bind(voice)
        .bind(block)
        .bind(state)
        .execute(&pool)
        .await
        .unwrap();
    }

    sqlite::migrate(&pool).await.unwrap();

    let left: Vec<String> =
        sqlx::query("SELECT voice || '/' || block_id AS e FROM audio_queue ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap()
            .iter()
            .map(|r| r.get("e"))
            .collect();
    assert_eq!(left, ["vivian/p1", "vivian/p2"]);
}
