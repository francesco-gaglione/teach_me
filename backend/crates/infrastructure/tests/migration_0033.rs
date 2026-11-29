//! Migration `0033` on a database at schema `0032` with lessons and attempts:
//! every row survives, existing lessons become 'standard', the attempts table
//! takes up to four attempts and keeps its uniqueness.

use infrastructure::sqlite::{self, Pool};
use sqlx::Row;
use uuid::Uuid;

const OWNER: &str = "00000000-0000-7000-8000-000000000001";
const T: &str = "2026-11-09T09:00:00.000Z";

async fn exec(pool: &Pool, sql: &'static str, binds: &[&str]) -> Result<(), sqlx::Error> {
    let mut q = sqlx::query(sql);
    for b in binds {
        q = q.bind(*b);
    }
    q.execute(pool).await.map(|_| ())
}

const INSERT_ATTEMPT: &str = "INSERT INTO attempts (id, lesson_id, block_id, kind, attempt_number, answer, outcome, answered_at, created_at) VALUES (?, 'l1', ?, 'open_answer', ?, '{\"text\":\"x\"}', 'incorrect', ?, ?)";

#[tokio::test]
async fn existing_lessons_and_attempts_survive_and_four_attempts_fit() {
    let dir = std::env::temp_dir().join(format!("teach_me_m33_{}", Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let pool = sqlite::connect(&format!("sqlite://{}", dir.join("t.db").display()))
        .await
        .unwrap();
    let mut m = sqlx::migrate!("../../migrations");
    let all = m.migrations.clone().into_owned();
    m.migrations = all.iter().filter(|x| x.version <= 32).cloned().collect();
    m.run(&pool).await.unwrap();

    exec(&pool, "INSERT INTO folders (id, user_id, name, name_key, position, created_at, updated_at) VALUES ('f1', ?, 'Lavoro', 'lavoro', 0, ?, ?)", &[OWNER, T, T]).await.unwrap();
    exec(&pool, "INSERT INTO topics (id, user_id, folder_id, title, title_key, state, created_at, updated_at) VALUES ('t1', ?, 'f1', 'Rust', 'rust', 'ready', ?, ?)", &[OWNER, T, T]).await.unwrap();
    exec(&pool, "INSERT INTO lessons (id, topic_id, number, title, objective, estimated_minutes, catalog_version, mission_version, document, plan, generation_job_id, created_at) VALUES ('l1', 't1', 1, 'L', 'o', 5, 1, 1, '{}', '{}', 'gj1', ?)", &[T]).await.unwrap();
    exec(&pool, INSERT_ATTEMPT, &["a1", "oa1", "1", T, T])
        .await
        .unwrap();
    exec(&pool, "INSERT INTO attempts (id, lesson_id, block_id, kind, attempt_number, answer, outcome, grade_verdict, grade_feedback, grade_misconception, answered_at, created_at) VALUES ('a2', 'l1', 'oa2', 'open_answer', 1, '{\"text\":\"y\"}', 'partial', 'partial', 'Quasi.', 'Pensa che...', ?, ?)", &[T, T]).await.unwrap();
    // The old CHECK refuses a third attempt.
    assert!(
        exec(&pool, INSERT_ATTEMPT, &["a3", "oa1", "3", T, T])
            .await
            .is_err()
    );

    sqlite::migrate(&pool).await.unwrap();

    let mode: String = sqlx::query_scalar("SELECT tutoring_mode FROM lessons WHERE id = 'l1'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(mode, "standard");

    let rows = sqlx::query("SELECT id, outcome, grade_verdict, grade_feedback, grade_misconception, grade_follow_up_number, grade_follow_up_question, grade_explained FROM attempts ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(rows.len(), 2);
    let second = &rows[1];
    assert_eq!(second.get::<String, _>("outcome"), "partial");
    assert_eq!(second.get::<String, _>("grade_feedback"), "Quasi.");
    assert_eq!(
        second.get::<String, _>("grade_misconception"),
        "Pensa che..."
    );
    assert_eq!(second.get::<Option<i64>, _>("grade_follow_up_number"), None);
    assert_eq!(second.get::<i64, _>("grade_explained"), 0);

    // Four attempts fit, a fifth and a duplicate do not.
    for (id, n) in [("n2", "2"), ("n3", "3"), ("n4", "4")] {
        exec(&pool, INSERT_ATTEMPT, &[id, "oa1", n, T, T])
            .await
            .unwrap();
    }
    assert!(
        exec(&pool, INSERT_ATTEMPT, &["n5", "oa1", "5", T, T])
            .await
            .is_err()
    );
    assert!(
        exec(&pool, INSERT_ATTEMPT, &["dup", "oa1", "4", T, T])
            .await
            .is_err()
    );
    // A follow-up needs both its columns.
    assert!(
        exec(
            &pool,
            "UPDATE attempts SET grade_follow_up_number = 1 WHERE id = 'a1'",
            &[]
        )
        .await
        .is_err()
    );
    // The lesson list index is back.
    let index: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM sqlite_master WHERE name = 'attempts_lesson_idx'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(index, 1);
    let (fk,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM pragma_foreign_key_check")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(fk, 0);
}

const INSERT_EVIDENCE: &str = "INSERT INTO skill_evidence (id, topic_id, user_id, skill_key, source, verdict, result, recall, exercise_class, probe, session_kind, session_id, attempt_id, level_before, level_after, created_at) VALUES (?, 't1', ?, 'k', 'exercise', 'correct', 'pass', 'unprompted', 'closed', 'standard', 'lesson', 's', ?, 0, 0, ?)";

#[tokio::test]
async fn one_evidence_row_per_attempt_is_enforced_by_the_store() {
    let pool = sqlite::connect("sqlite::memory:").await.unwrap();
    sqlite::migrate(&pool).await.unwrap();
    exec(&pool, "INSERT INTO folders (id, user_id, name, name_key, position, created_at, updated_at) VALUES ('f1', ?, 'Lavoro', 'lavoro', 0, ?, ?)", &[OWNER, T, T]).await.unwrap();
    exec(&pool, "INSERT INTO topics (id, user_id, folder_id, title, title_key, state, created_at, updated_at) VALUES ('t1', ?, 'f1', 'Rust', 'rust', 'ready', ?, ?)", &[OWNER, T, T]).await.unwrap();
    let with_attempt = |id: &'static str, attempt: Option<&'static str>| {
        let mut q = sqlx::query(INSERT_EVIDENCE).bind(id).bind(OWNER);
        q = q.bind(attempt).bind(T);
        q
    };
    with_attempt("e1", Some("a1")).execute(&pool).await.unwrap();
    assert!(with_attempt("e2", Some("a1")).execute(&pool).await.is_err());
    // Evidence without an attempt is not limited.
    with_attempt("e3", None).execute(&pool).await.unwrap();
    with_attempt("e4", None).execute(&pool).await.unwrap();
}
