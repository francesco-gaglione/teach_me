//! Migration `0032` on a database at schema `0031`: topics with a
//! decomposition get version 1 and timestamps from `updated_at`.

use infrastructure::sqlite::{self, Pool};
use sqlx::Row;
use uuid::Uuid;

const OWNER: &str = "00000000-0000-7000-8000-000000000001";
const T: &str = "2026-11-09T09:00:00.000Z";
const LATER: &str = "2026-11-10T09:00:00.000Z";

type Stamps = (String, Option<i64>, Option<String>, Option<String>);

async fn database_at_0031(path: &std::path::Path) -> Pool {
    let pool = sqlite::connect(&format!("sqlite://{}", path.display()))
        .await
        .unwrap();
    let mut m = sqlx::migrate!("../../migrations");
    let all = m.migrations.clone().into_owned();
    m.migrations = all.iter().filter(|x| x.version <= 31).cloned().collect();
    m.run(&pool).await.unwrap();
    sqlx::query("INSERT INTO folders (id, user_id, name, name_key, position, created_at, updated_at) VALUES ('f1', ?, 'Lavoro', 'lavoro', 0, ?, ?)")
        .bind(OWNER).bind(T).bind(T).execute(&pool).await.unwrap();
    for (id, state) in [
        ("t_none", "none"),
        ("t_prop", "proposed"),
        ("t_conf", "confirmed"),
    ] {
        sqlx::query("INSERT INTO topics (id, user_id, folder_id, title, title_key, state, skills_state, created_at, updated_at) VALUES (?, ?, 'f1', ?, ?, 'ready', ?, ?, ?)")
            .bind(id).bind(OWNER).bind(id).bind(id).bind(state).bind(T).bind(LATER)
            .execute(&pool).await.unwrap();
    }
    pool
}

#[tokio::test]
async fn legacy_topics_get_version_and_timestamps_from_updated_at() {
    let dir = std::env::temp_dir().join(format!("teach_me_m32_{}", Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let pool = database_at_0031(&dir.join("t.db")).await;

    sqlite::migrate(&pool).await.unwrap();

    let rows = sqlx::query(
        "SELECT id, skills_version, skills_proposed_at, skills_confirmed_at FROM topics ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let got: Vec<Stamps> = rows
        .iter()
        .map(|r| {
            (
                r.get("id"),
                r.get("skills_version"),
                r.get("skills_proposed_at"),
                r.get("skills_confirmed_at"),
            )
        })
        .collect();
    let l = Some(LATER.to_string());
    assert_eq!(
        got,
        vec![
            ("t_conf".into(), Some(1), l.clone(), l.clone()),
            ("t_none".into(), None, None, None),
            ("t_prop".into(), Some(1), l, None),
        ]
    );
}

#[tokio::test]
async fn a_generating_topic_with_skills_gets_version_one_and_no_timestamps() {
    // A re-decomposition in flight at upgrade time: the map is `generating`
    // but its skills exist, so it is version 1 (the old map stays in use). One
    // that is `generating` with nothing stored has no version yet.
    let dir = std::env::temp_dir().join(format!("teach_me_m32g_{}", Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let pool = database_at_0031(&dir.join("t.db")).await;
    for id in ["t_gen_skills", "t_gen_empty"] {
        sqlx::query("INSERT INTO topics (id, user_id, folder_id, title, title_key, state, skills_state, created_at, updated_at) VALUES (?, ?, 'f1', ?, ?, 'ready', 'generating', ?, ?)")
            .bind(id).bind(OWNER).bind(id).bind(id).bind(T).bind(LATER)
            .execute(&pool).await.unwrap();
    }
    sqlx::query("INSERT INTO skill_branches (topic_id, user_id, key, name, position) VALUES ('t_gen_skills', ?, 'b', 'B', 0)")
        .bind(OWNER).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO skills (topic_id, user_id, key, branch_key, name, description, position) VALUES ('t_gen_skills', ?, 's1', 'b', 'S', 'd', 0)")
        .bind(OWNER).execute(&pool).await.unwrap();

    sqlite::migrate(&pool).await.unwrap();

    let rows = sqlx::query(
        "SELECT id, skills_version, skills_proposed_at, skills_confirmed_at FROM topics \
         WHERE id LIKE 't_gen%' ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let got: Vec<Stamps> = rows
        .iter()
        .map(|r| {
            (
                r.get("id"),
                r.get("skills_version"),
                r.get("skills_proposed_at"),
                r.get("skills_confirmed_at"),
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            ("t_gen_empty".into(), None, None, None),
            ("t_gen_skills".into(), Some(1), None, None),
        ]
    );
}
