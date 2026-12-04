//! Migration `0035` on a database at schema `0034`: a topic with a skill map
//! is stamped with its current confirmed mission version, so the first start
//! after the upgrade does not decompose it again.

use infrastructure::sqlite::{self, Pool};
use sqlx::Row;
use uuid::Uuid;

const OWNER: &str = "00000000-0000-7000-8000-000000000001";
const T: &str = "2026-11-09T09:00:00.000Z";

async fn database_at_0034(path: &std::path::Path) -> Pool {
    let pool = sqlite::connect(&format!("sqlite://{}", path.display()))
        .await
        .unwrap();
    let mut m = sqlx::migrate!("../../migrations");
    let all = m.migrations.clone().into_owned();
    m.migrations = all.iter().filter(|x| x.version <= 34).cloned().collect();
    m.run(&pool).await.unwrap();
    sqlx::query("INSERT INTO folders (id, user_id, name, name_key, position, created_at, updated_at) VALUES ('f1', ?, 'Lavoro', 'lavoro', 0, ?, ?)")
        .bind(OWNER).bind(T).bind(T).execute(&pool).await.unwrap();
    // (id, skills_state, skills_version)
    for (id, state, version) in [
        ("t_map", "confirmed", Some(2)),
        ("t_regen", "generating", Some(1)),
        ("t_nomission", "proposed", Some(1)),
        ("t_none", "none", None),
        ("t_bare", "none", None),
    ] {
        sqlx::query("INSERT INTO topics (id, user_id, folder_id, title, title_key, state, skills_state, skills_version, created_at, updated_at) VALUES (?, ?, 'f1', ?, ?, 'ready', ?, ?, ?, ?)")
            .bind(id).bind(OWNER).bind(id).bind(id).bind(state).bind(version).bind(T).bind(T)
            .execute(&pool).await.unwrap();
    }
    // t_map and t_regen: version 1 superseded, version 2 confirmed, version 3
    // only a draft. t_none has a confirmed mission but no map.
    for (topic, version, status) in [
        ("t_map", 1, "superseded"),
        ("t_map", 2, "confirmed"),
        ("t_map", 3, "draft"),
        ("t_regen", 1, "confirmed"),
        ("t_none", 1, "confirmed"),
    ] {
        let confirmed = (status != "draft").then_some(T);
        let superseded = (status == "superseded").then_some(T);
        sqlx::query("INSERT INTO missions (topic_id, version, status, why, success_criteria, mission_constraints, out_of_scope, created_at, confirmed_at, superseded_at) VALUES (?, ?, ?, 'w', '[]', '[]', '[]', ?, ?, ?)")
            .bind(topic).bind(version).bind(status).bind(T).bind(confirmed).bind(superseded)
            .execute(&pool).await.unwrap();
    }
    pool
}

#[tokio::test]
async fn existing_maps_are_stamped_with_the_current_confirmed_mission() {
    let dir = std::env::temp_dir().join(format!("teach_me_m35_{}", Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let pool = database_at_0034(&dir.join("t.db")).await;

    sqlite::migrate(&pool).await.unwrap();

    let rows = sqlx::query("SELECT id, skills_mission_version FROM topics ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap();
    let got: Vec<(String, Option<i64>)> = rows
        .iter()
        .map(|r| (r.get("id"), r.get("skills_mission_version")))
        .collect();
    assert_eq!(
        got,
        vec![
            // No map and no mission at all.
            ("t_bare".into(), None),
            ("t_map".into(), Some(2)),
            // Still `generating` but with a map: stamped too.
            ("t_nomission".into(), None),
            ("t_none".into(), None),
            ("t_regen".into(), Some(1)),
        ]
    );
}
