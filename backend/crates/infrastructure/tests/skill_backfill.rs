//! The adapter side of `skill_backfill`: `save_backfill` writes the map, the
//! assignments on records and on cards in one transaction, and
//! `record_review_histories` reads the votes that were not undone.

use domain::{
    LearningRecordId, LearningRepository, RecordSkill, SkillBranch, SkillDraft, SkillKey,
    SkillRepository, SkillTree, TopicId, TopicTitle, UserId,
};
use infrastructure::sqlite::{self, Pool};
use infrastructure::{SqliteLearningRepository, SqliteSkillRepository};
use time::macros::datetime;
use uuid::Uuid;

const T: &str = "2026-11-09T09:00:00.000Z";

fn id(prefix: u128, n: u128) -> String {
    Uuid::from_u128(prefix * 1000 + n).to_string()
}

fn topic(n: u128) -> String {
    id(1, n)
}

fn record(n: u128) -> String {
    id(2, n)
}

fn card(n: u128) -> String {
    id(3, n)
}

fn key(s: &str) -> SkillKey {
    SkillKey::parse(s).unwrap()
}

fn tree() -> Vec<SkillBranch> {
    let drafts = (0..4)
        .map(|i| SkillDraft {
            key: format!("s{i}"),
            name: format!("Skill {i}"),
            description: "does a thing".into(),
        })
        .collect();
    SkillTree::flat(&TopicTitle::parse("Rust").unwrap(), drafts)
        .unwrap()
        .branches()
        .to_vec()
}

fn record_id(n: u128) -> LearningRecordId {
    LearningRecordId::new(Uuid::from_u128(2 * 1000 + n))
}

fn topic_id(n: u128) -> TopicId {
    TopicId::new(Uuid::from_u128(1000 + n))
}

async fn exec(pool: &Pool, sql: &'static str, binds: &[&str]) {
    let mut q = sqlx::query(sql);
    for b in binds {
        q = q.bind(*b);
    }
    q.execute(pool).await.unwrap();
}

/// Topic 1 (and 2) with a lesson, records 1-3 (topic 1) and 9 (topic 2), a
/// card for records 1, 3 and 9. Topic 1 starts `generating`.
async fn seed() -> Pool {
    let pool = sqlite::connect("sqlite::memory:").await.unwrap();
    sqlite::migrate(&pool).await.unwrap();
    let owner = UserId::OWNER.to_string();
    exec(&pool, "INSERT INTO folders (id, user_id, name, name_key, position, created_at, updated_at) VALUES ('f1', ?, 'F', 'f', 0, ?, ?)", &[&owner, T, T]).await;
    for n in [1, 2] {
        let t = topic(n);
        let title = format!("T{n}");
        exec(&pool, "INSERT INTO topics (id, user_id, folder_id, title, title_key, state, created_at, updated_at) VALUES (?, ?, 'f1', ?, ?, 'ready', ?, ?)", &[&t, &owner, &title, &title, T, T]).await;
        let lesson = id(4, n);
        let job = format!("gj{n}");
        exec(&pool, "INSERT INTO lessons (id, topic_id, number, title, objective, estimated_minutes, catalog_version, mission_version, document, plan, generation_job_id, created_at) VALUES (?, ?, 1, 'L', 'o', 5, 1, 1, '{}', '{}', ?, ?)", &[&lesson, &t, &job, T]).await;
    }
    exec(
        &pool,
        "UPDATE topics SET skills_state = 'generating' WHERE id = ?",
        &[&topic(1)],
    )
    .await;
    for (n, topic_n) in [(1, 1), (2, 1), (3, 1), (9, 2)] {
        let (r, t, l) = (record(n), topic(topic_n), id(4, topic_n));
        let number = n.to_string();
        exec(&pool, "INSERT INTO learning_records (id, topic_id, number, kind, title, body, evidence, lesson_id, created_at) VALUES (?, ?, ?, 'demonstrated', 't', 'b', 'e', ?, ?)", &[&r, &t, &number, &l, T]).await;
    }
    for (n, topic_n) in [(1, 1), (3, 1), (9, 2)] {
        let (c, r, t, l) = (card(n), record(n), topic(topic_n), id(4, topic_n));
        exec(&pool, "INSERT INTO review_cards (id, topic_id, lesson_id, record_id, front, back, created_at) VALUES (?, ?, ?, ?, 'q', 'a', ?)", &[&c, &t, &l, &r, T]).await;
    }
    pool
}

async fn skill_key_of(pool: &Pool, table: &str, _column: &str, value: &str) -> Option<String> {
    let sql = match table {
        "learning_records" => "SELECT skill_key FROM learning_records WHERE id = ?",
        _ => "SELECT skill_key FROM review_cards WHERE id = ?",
    };
    sqlx::query_scalar(sql)
        .bind(value)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_backfill_saves_the_map_and_the_assignments_together() {
    let pool = seed().await;
    let skills = SqliteSkillRepository::new(pool.clone());

    let saved = skills
        .save_backfill(
            UserId::OWNER,
            topic_id(1),
            &tree(),
            1,
            2,
            datetime!(2026-11-10 10:00 UTC),
            &[
                RecordSkill {
                    record_id: record_id(1),
                    skill_key: key("s1"),
                },
                RecordSkill {
                    record_id: record_id(2),
                    skill_key: key("s2"),
                },
            ],
        )
        .await
        .unwrap();

    assert!(saved);
    assert_eq!(
        skill_key_of(&pool, "learning_records", "id", &record(1))
            .await
            .as_deref(),
        Some("s1")
    );
    assert_eq!(
        skill_key_of(&pool, "learning_records", "id", &record(2))
            .await
            .as_deref(),
        Some("s2")
    );
    // Left out: record 3 and its card keep NULL. The card of record 1 follows it.
    assert_eq!(
        skill_key_of(&pool, "learning_records", "id", &record(3)).await,
        None
    );
    assert_eq!(
        skill_key_of(&pool, "review_cards", "id", &card(3)).await,
        None
    );
    assert_eq!(
        skill_key_of(&pool, "review_cards", "id", &card(1))
            .await
            .as_deref(),
        Some("s1")
    );
    // Another topic is not touched.
    assert_eq!(
        skill_key_of(&pool, "review_cards", "id", &card(9)).await,
        None
    );
    let state: String = sqlx::query_scalar("SELECT skills_state FROM topics WHERE id = ?")
        .bind(topic(1))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(state, "proposed");
    assert_eq!(
        skills
            .built_from_mission(UserId::OWNER, topic_id(1))
            .await
            .unwrap(),
        Some(2)
    );
    assert_eq!(
        skills.branches(UserId::OWNER, topic_id(1)).await.unwrap()[0]
            .skills
            .len(),
        4
    );
}

#[tokio::test]
async fn a_backfill_on_a_map_that_is_not_generating_writes_nothing() {
    let pool = seed().await;
    exec(
        &pool,
        "UPDATE topics SET skills_state = 'confirmed' WHERE id = ?",
        &[&topic(1)],
    )
    .await;
    let skills = SqliteSkillRepository::new(pool.clone());

    let saved = skills
        .save_backfill(
            UserId::OWNER,
            topic_id(1),
            &tree(),
            1,
            1,
            datetime!(2026-11-10 10:00 UTC),
            &[RecordSkill {
                record_id: record_id(1),
                skill_key: key("s1"),
            }],
        )
        .await
        .unwrap();

    assert!(!saved);
    assert_eq!(
        skill_key_of(&pool, "learning_records", "id", &record(1)).await,
        None
    );
    assert_eq!(
        skill_key_of(&pool, "review_cards", "id", &card(1)).await,
        None
    );
    let stored = skills.branches(UserId::OWNER, topic_id(1)).await.unwrap();
    assert_eq!(stored.len(), 0);
}

#[tokio::test]
async fn the_review_history_counts_the_votes_that_were_not_undone() {
    let pool = seed().await;
    let vote = |log: u128,
                card_n: u128,
                rating: &'static str,
                at: &'static str,
                undone: Option<&'static str>| {
        let pool = pool.clone();
        async move {
            sqlx::query("INSERT INTO review_logs (id, card_id, rating, reviewed_at, state_before, state_after, created_at, undone_at) VALUES (?, ?, ?, ?, '{}', '{}', ?, ?)")
                .bind(id(5, log))
                .bind(card(card_n))
                .bind(rating)
                .bind(at)
                .bind(at)
                .bind(undone)
                .execute(&pool)
                .await
                .unwrap();
        }
    };
    // Card 1: two successes, two agains (the latest on the 13th), plus an
    // undone again and an undone easy that count for nothing.
    vote(1, 1, "good", "2026-11-10T10:00:00.000Z", None).await;
    vote(2, 1, "hard", "2026-11-11T10:00:00.000Z", None).await;
    vote(3, 1, "again", "2026-11-13T10:00:00.000Z", None).await;
    vote(4, 1, "again", "2026-11-12T10:00:00.000Z", None).await;
    vote(
        5,
        1,
        "again",
        "2026-11-14T10:00:00.000Z",
        Some("2026-11-14T10:01:00.000Z"),
    )
    .await;
    vote(
        6,
        1,
        "easy",
        "2026-11-14T11:00:00.000Z",
        Some("2026-11-14T11:01:00.000Z"),
    )
    .await;
    // Card 3 has only an undone vote; card 9 is in another topic.
    vote(
        7,
        3,
        "good",
        "2026-11-10T10:00:00.000Z",
        Some("2026-11-10T10:01:00.000Z"),
    )
    .await;
    vote(8, 9, "good", "2026-11-10T10:00:00.000Z", None).await;

    let histories = SqliteLearningRepository::new(pool)
        .record_review_histories(topic_id(1))
        .await
        .unwrap();

    assert_eq!(histories.len(), 1, "{histories:?}");
    assert_eq!(histories[0].record_id, record_id(1));
    assert_eq!(histories[0].history.successful_reviews, 2);
    assert_eq!(
        histories[0].history.last_again_at,
        Some(datetime!(2026-11-13 10:00 UTC))
    );
}

#[tokio::test]
async fn a_backfill_overwrites_the_estimate_of_rows_that_already_exist() {
    let pool = seed().await;
    let skills = SqliteSkillRepository::new(pool.clone());
    // A leftover row: same key, level 4, not estimated.
    skills
        .replace_tree(UserId::OWNER, topic_id(1), &tree())
        .await
        .unwrap();
    exec(&pool, "UPDATE skills SET level = 4, peak_level = 4, estimated = 0 WHERE topic_id = ? AND key = 's1'", &[&topic(1)]).await;
    let mut branches = tree();
    let s1 = &mut branches[0].skills[1];
    s1.level = domain::SkillLevel::new(3).unwrap();
    s1.peak_level = domain::SkillLevel::ZERO;
    s1.estimated = true;

    let saved = skills
        .save_backfill(
            UserId::OWNER,
            topic_id(1),
            &branches,
            1,
            1,
            datetime!(2026-11-10 10:00 UTC),
            &[],
        )
        .await
        .unwrap();

    assert!(saved);
    let stored = skills.branches(UserId::OWNER, topic_id(1)).await.unwrap();
    let s1 = stored[0]
        .skills
        .iter()
        .find(|s| s.key == key("s1"))
        .unwrap();
    assert_eq!(s1.level.get(), 3);
    assert_eq!(s1.peak_level.get(), 0);
    assert!(s1.estimated);
}

#[tokio::test]
async fn an_assignment_naming_a_record_of_another_topic_is_ignored() {
    let pool = seed().await;
    let skills = SqliteSkillRepository::new(pool.clone());

    let saved = skills
        .save_backfill(
            UserId::OWNER,
            topic_id(1),
            &tree(),
            1,
            1,
            datetime!(2026-11-10 10:00 UTC),
            &[RecordSkill {
                record_id: record_id(9),
                skill_key: key("s1"),
            }],
        )
        .await
        .unwrap();

    assert!(saved);
    assert_eq!(
        skill_key_of(&pool, "learning_records", "id", &record(9)).await,
        None
    );
    assert_eq!(
        skill_key_of(&pool, "review_cards", "id", &card(9)).await,
        None
    );
}
