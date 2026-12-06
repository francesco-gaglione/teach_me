//! End-to-end tests of the skill map and the tutoring settings of a topic
//! (`docs/contracts/skills.md` §3-§5, §10; `folders-topics.md` §1-§3), over the
//! real router and SQLite, in process.

mod common;

use axum::http::{Method, StatusCode};
use common::TOKEN;
use common::harness::{Harness, Res};
use domain::{
    JobRepository, SkillDraft, SkillKey, SkillLevel, SkillRepository, SkillTree, SkillsStamps,
    SkillsState, TopicId, TopicRepository, TopicTitle, UserId,
};
use infrastructure::{SqliteSkillRepository, SqliteTopicRepository};
use serde_json::{Value, json};

fn draft(key: &str) -> SkillDraft {
    SkillDraft {
        key: key.into(),
        name: format!("Skill {key}"),
        description: "What it is".into(),
    }
}

struct Fixture {
    h: Harness,
    topic: String,
}

impl Fixture {
    async fn new() -> Self {
        let h = Harness::new(vec![]).await;
        let folder = h.folder(TOKEN, "F").await;
        let topic = h.topic(TOKEN, &folder, "Rust").await;
        Self { h, topic }
    }

    fn id(&self) -> TopicId {
        TopicId::new(self.topic.parse().unwrap())
    }

    fn skills_path(&self) -> String {
        format!("/api/v1/topics/{}/skills", self.topic)
    }

    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> Res {
        self.h.request(Some(TOKEN), method, path, body).await
    }

    async fn patch(&self, body: Value) -> Res {
        self.call(
            Method::PATCH,
            &format!("/api/v1/topics/{}", self.topic),
            Some(body),
        )
        .await
    }

    async fn confirm(&self, body: Value) -> Res {
        self.call(
            Method::POST,
            &format!("{}/confirm", self.skills_path()),
            Some(body),
        )
        .await
    }

    /// A flat decomposition of four skills, in the given state.
    async fn seed(&self, state: SkillsState) {
        let title = TopicTitle::parse("Rust").unwrap();
        let tree = SkillTree::flat(&title, ["a", "b", "c", "d"].map(draft).to_vec()).unwrap();
        let skills = SqliteSkillRepository::new(self.h.pool.clone());
        skills
            .replace_tree(UserId::OWNER, self.id(), tree.branches())
            .await
            .unwrap();
        let at = time::macros::datetime!(2026-11-08 10:00:00 UTC);
        let stored = matches!(state, SkillsState::Proposed | SkillsState::Confirmed);
        let stamps = SkillsStamps {
            version: stored.then_some(1),
            proposed_at: stored.then_some(at),
            confirmed_at: (state == SkillsState::Confirmed).then_some(at),
        };
        assert!(
            SqliteTopicRepository::new(self.h.pool.clone())
                .transition_skills_state(
                    UserId::OWNER,
                    self.id(),
                    SkillsState::None,
                    state,
                    stamps,
                    at
                )
                .await
                .unwrap()
        );
    }

    async fn complete(&self) {
        SqliteTopicRepository::new(self.h.pool.clone())
            .update_completion(
                UserId::OWNER,
                self.id(),
                domain::TopicCompletion::Completed,
                Some(time::macros::datetime!(2026-11-08 10:00:00 UTC)),
            )
            .await
            .unwrap();
    }

    async fn set_level(&self, key: &str, level: u8) {
        let skills = SqliteSkillRepository::new(self.h.pool.clone());
        let branches = skills.branches(UserId::OWNER, self.id()).await.unwrap();
        let mut skill = branches
            .into_iter()
            .flat_map(|b| b.skills)
            .find(|s| s.key == SkillKey::parse(key).unwrap())
            .unwrap();
        skill.level = SkillLevel::new(level).unwrap();
        skill.peak_level = skill.level;
        skills
            .update_skill(UserId::OWNER, self.id(), &skill)
            .await
            .unwrap();
    }
}

fn assert_validation(r: &Res, expected: &[(&str, &str)]) {
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", r.body);
    assert_eq!(r.body["error"]["code"], "validation_failed");
    let got: Vec<(String, String)> = r.body["error"]["details"]
        .as_array()
        .unwrap_or_else(|| panic!("details missing: {}", r.body))
        .iter()
        .map(|d| {
            (
                d["field"].as_str().unwrap().to_owned(),
                d["issue"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let expected: Vec<(String, String)> = expected
        .iter()
        .map(|(f, i)| ((*f).to_owned(), (*i).to_owned()))
        .collect();
    assert_eq!(got, expected);
}

fn assert_error(r: &Res, status: StatusCode, code: &str) {
    assert_eq!(r.status, status, "{}", r.body);
    assert_eq!(r.body["error"]["code"], code, "{}", r.body);
}

// ------------------------------------------------------------ skill map

#[tokio::test]
async fn reading_a_map_older_than_the_confirmed_mission_queues_a_decomposition_once() {
    // Proves `state.rs` wires the catch-up into both reads: the map was built
    // from mission 1, mission 2 is confirmed and nothing is running.
    let f = Fixture::new().await;
    f.seed(SkillsState::Proposed).await;
    let ts = "2026-11-08T10:00:00.000Z";
    sqlx::query("UPDATE topics SET skills_mission_version = 1 WHERE id = ?")
        .bind(&f.topic)
        .execute(&f.h.pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO missions (topic_id, version, status, why, success_criteria, mission_constraints, out_of_scope, created_at, confirmed_at) VALUES (?, 2, 'confirmed', 'Read axum', '[\"Read a service\"]', '[]', '[]', ?, ?)")
        .bind(&f.topic)
        .bind(ts)
        .bind(ts)
        .execute(&f.h.pool)
        .await
        .unwrap();

    let first = f.call(Method::GET, &f.skills_path(), None).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    assert_eq!(first.body["status"], "generating");
    let second = f
        .call(
            Method::GET,
            &format!("/api/v1/topics/{}/next-step", f.topic),
            None,
        )
        .await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.body);
    let jobs: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM jobs WHERE topic_id = ? AND kind = 'skill_decomposition'",
    )
    .bind(&f.topic)
    .fetch_one(&f.h.pool)
    .await
    .unwrap();
    assert_eq!(jobs, 1);
}

#[tokio::test]
async fn reading_a_ready_topic_without_map_starts_the_backfill_once() {
    // Proves `state.rs` wires the backfill into both reads.
    let f = Fixture::new().await;
    sqlx::query("UPDATE topics SET state = 'ready' WHERE id = ?")
        .bind(&f.topic)
        .execute(&f.h.pool)
        .await
        .unwrap();

    let first = f.call(Method::GET, &f.skills_path(), None).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    assert_eq!(first.body["status"], "generating");
    let second = f
        .call(
            Method::GET,
            &format!("/api/v1/topics/{}/next-step", f.topic),
            None,
        )
        .await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.body);

    let jobs: Vec<(String, String)> =
        sqlx::query_as("SELECT id, kind FROM jobs WHERE topic_id = ?")
            .bind(&f.topic)
            .fetch_all(&f.h.pool)
            .await
            .unwrap();
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!(jobs[0].1, "skill_backfill");
    assert_eq!(first.body["job_id"], jobs[0].0);
    let topic = f
        .call(Method::GET, &format!("/api/v1/topics/{}", f.topic), None)
        .await;
    assert_eq!(topic.body["skills_state"], "generating");
}

#[tokio::test]
async fn a_topic_without_decomposition_reads_as_generating() {
    let f = Fixture::new().await;
    let r = f.call(Method::GET, &f.skills_path(), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(
        r.body,
        json!({
            "topic_id": f.topic,
            "version": null,
            "status": "generating",
            "structure": "flat",
            "tutoring_mode": "socratic",
            "target_level": 4,
            "completion": "in_progress",
            "average_percent": 0,
            "branches": [],
            "final_assessment": { "status": "locked", "available_at": null },
            "job_id": null,
            "proposed_at": null,
            "confirmed_at": null,
        })
    );
    let topic = f
        .call(Method::GET, &format!("/api/v1/topics/{}", f.topic), None)
        .await;
    assert_eq!(topic.body["skills_state"], "none", "a read starts nothing");
}

#[tokio::test]
async fn the_map_has_the_fields_of_the_contract() {
    let f = Fixture::new().await;
    f.seed(SkillsState::Proposed).await;
    f.set_level("a", 4).await;
    f.set_level("b", 1).await;
    let r = f.call(Method::GET, &f.skills_path(), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["status"], "proposed");
    assert_eq!(r.body["version"], 1);
    assert_eq!(r.body["structure"], "flat");
    let branch = &r.body["branches"][0];
    assert_eq!(branch["key"], "main");
    assert_eq!(branch["name"], "Rust");
    assert_eq!(branch["position"], 0);
    assert_eq!(branch["status"], "not_started");
    // a 100, b 25, c 0, d 0: mean 31.25.
    assert_eq!(branch["average_percent"], 31);
    assert_eq!(r.body["average_percent"], 31);
    assert_eq!(branch["weakest_skill_key"], "c");
    assert_eq!(
        branch["skills"][1],
        json!({
            "key": "b",
            "branch_key": "main",
            "name": "Skill b",
            "description": "What it is",
            "position": 1,
            "status": "active",
            "level": 1,
            "peak_level": 1,
            "estimated": false,
            "percent": 25,
            "below_target": true,
            "last_checked_at": null,
            "level_changed_at": null,
            "recheck_due_at": null,
        })
    );
    assert_eq!(branch["skills"][0]["percent"], 100);
    assert_eq!(branch["skills"][0]["below_target"], false);
    assert!(!r.body.to_string().contains("last_demoted_at"));
}

#[tokio::test]
async fn confirming_opens_the_decomposition_once() {
    let f = Fixture::new().await;
    // Nothing to confirm yet.
    assert_error(
        &f.confirm(json!({ "version": 1 })).await,
        StatusCode::CONFLICT,
        "conflict",
    );
    f.seed(SkillsState::Proposed).await;
    assert_error(
        &f.confirm(json!({ "version": 2 })).await,
        StatusCode::CONFLICT,
        "conflict",
    );
    let r = f.confirm(json!({ "version": 1 })).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["status"], "confirmed");
    assert_eq!(r.body["version"], 1);
    assert_eq!(r.body["proposed_at"], "2026-11-08T10:00:00.000Z");
    assert!(r.body["confirmed_at"].is_string(), "{}", r.body);
    let topic = f
        .call(Method::GET, &format!("/api/v1/topics/{}", f.topic), None)
        .await;
    assert_eq!(topic.body["skills_state"], "confirmed");
    // Already confirmed: no longer open.
    assert_error(
        &f.confirm(json!({ "version": 1 })).await,
        StatusCode::CONFLICT,
        "conflict",
    );
}

#[tokio::test]
async fn confirm_validates_the_version() {
    let f = Fixture::new().await;
    f.seed(SkillsState::Proposed).await;
    for body in [
        json!({}),
        json!({ "version": null }),
        json!({ "version": "1" }),
        json!({ "version": 0 }),
        json!({ "version": 1.5 }),
    ] {
        assert_validation(&f.confirm(body).await, &[("version", "invalid")]);
    }
    let topic = f
        .call(Method::GET, &format!("/api/v1/topics/{}", f.topic), None)
        .await;
    assert_eq!(topic.body["skills_state"], "proposed");
}

#[tokio::test]
async fn the_existence_of_the_topic_comes_before_the_body() {
    let f = Fixture::new().await;
    let missing = "01933b4e-8f2a-7c3d-9e1f-2a3b4c5d6e7f";
    let path = format!("/api/v1/topics/{missing}/skills/confirm");
    let r = f
        .call(Method::POST, &path, Some(json!({ "version": "x" })))
        .await;
    assert_error(&r, StatusCode::NOT_FOUND, "not_found");
    let r = f
        .call(Method::GET, "/api/v1/topics/not-an-id/skills", None)
        .await;
    assert_error(&r, StatusCode::BAD_REQUEST, "invalid_id");
}

#[tokio::test]
async fn another_users_topic_is_a_404() {
    let f = Fixture::new().await;
    f.seed(SkillsState::Proposed).await;
    let other = f.h.user("other", false).await;
    let get =
        f.h.request(Some(&other), Method::GET, &f.skills_path(), None)
            .await;
    assert_error(&get, StatusCode::NOT_FOUND, "not_found");
    let confirm =
        f.h.request(
            Some(&other),
            Method::POST,
            &format!("{}/confirm", f.skills_path()),
            Some(json!({ "version": 1 })),
        )
        .await;
    assert_error(&confirm, StatusCode::NOT_FOUND, "not_found");
    let patch =
        f.h.request(
            Some(&other),
            Method::PATCH,
            &format!("/api/v1/topics/{}", f.topic),
            Some(json!({ "tutoring_mode": "standard" })),
        )
        .await;
    assert_error(&patch, StatusCode::NOT_FOUND, "not_found");
    // The owner's decomposition is untouched.
    let own = f.call(Method::GET, &f.skills_path(), None).await;
    assert_eq!(own.body["status"], "proposed");
    assert_eq!(own.body["tutoring_mode"], "socratic");
}

// ---------------------------------------------------- tutoring settings

#[tokio::test]
async fn a_topic_shows_its_tutoring_fields() {
    let f = Fixture::new().await;
    let r = f
        .call(Method::GET, &format!("/api/v1/topics/{}", f.topic), None)
        .await;
    assert_eq!(r.body["tutoring_mode"], "socratic");
    assert_eq!(r.body["target_level"], 4);
    assert_eq!(r.body["completion"], "in_progress");
    assert_eq!(r.body["completed_at"], Value::Null);
    assert_eq!(r.body["skills_state"], "none");
    assert_eq!(r.body["last_check_via"], Value::Null);
}

#[tokio::test]
async fn patching_mode_and_target_changes_nothing_else() {
    let f = Fixture::new().await;
    f.seed(SkillsState::Confirmed).await;
    f.set_level("a", 3).await;
    let before = f.call(Method::GET, &f.skills_path(), None).await;
    f.h.set_time(time::macros::datetime!(2026-11-09 08:00:00 UTC));
    let r = f
        .patch(json!({ "tutoring_mode": "standard", "target_level": 5 }))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["tutoring_mode"], "standard");
    assert_eq!(r.body["target_level"], 5);
    assert_eq!(r.body["skills_state"], "confirmed");
    assert_eq!(r.body["completion"], "in_progress");
    assert_eq!(r.body["updated_at"], "2026-11-09T08:00:00.000Z");
    // Back to socratic: levels and evidence are kept, only the percent
    // follows the target.
    let back = f
        .patch(json!({ "tutoring_mode": "socratic", "target_level": 4 }))
        .await;
    assert_eq!(back.body["tutoring_mode"], "socratic");
    let after = f.call(Method::GET, &f.skills_path(), None).await;
    assert_eq!(after.body, before.body);
    assert_eq!(after.body["branches"][0]["skills"][0]["level"], 3);
}

#[tokio::test]
async fn raising_the_target_of_a_completed_topic_returns_needs_recheck() {
    let f = Fixture::new().await;
    f.seed(SkillsState::Confirmed).await;
    for (key, n) in [("a", 5), ("b", 4), ("c", 4), ("d", 5)] {
        f.set_level(key, n).await;
    }
    f.complete().await;
    let r = f.patch(json!({ "target_level": 5 })).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["completion"], "needs_recheck");
    assert_eq!(r.body["completed_at"], Value::Null);
    let again = f.patch(json!({ "target_level": 5 })).await;
    assert_eq!(again.body["completion"], "needs_recheck");
}

#[tokio::test]
async fn a_mode_only_patch_leaves_completion_untouched() {
    let f = Fixture::new().await;
    f.seed(SkillsState::Confirmed).await;
    for (key, n) in [("a", 4), ("b", 4), ("c", 3), ("d", 3)] {
        f.set_level(key, n).await;
    }
    f.complete().await;
    let r = f.patch(json!({ "tutoring_mode": "standard" })).await;
    assert_eq!(r.body["completion"], "completed");
}

#[tokio::test]
async fn a_patch_with_mode_and_target_recomputes_completion() {
    let f = Fixture::new().await;
    f.seed(SkillsState::Confirmed).await;
    for (key, n) in [("a", 4), ("b", 4), ("c", 4), ("d", 4)] {
        f.set_level(key, n).await;
    }
    f.complete().await;
    let r = f
        .patch(json!({ "tutoring_mode": "standard", "target_level": 5 }))
        .await;
    assert_eq!(r.body["tutoring_mode"], "standard");
    assert_eq!(r.body["target_level"], 5);
    assert_eq!(r.body["completion"], "needs_recheck");
    let map = f.call(Method::GET, &f.skills_path(), None).await;
    assert_eq!(map.body["completion"], "needs_recheck");
}

#[tokio::test]
async fn the_map_follows_the_mode_and_target_of_the_topic() {
    let f = Fixture::new().await;
    f.seed(SkillsState::Confirmed).await;
    f.set_level("a", 3).await;
    f.patch(json!({ "tutoring_mode": "standard", "target_level": 5 }))
        .await;
    let r = f.call(Method::GET, &f.skills_path(), None).await;
    assert_eq!(r.body["tutoring_mode"], "standard");
    assert_eq!(r.body["target_level"], 5);
    assert_eq!(r.body["branches"][0]["skills"][0]["percent"], 60);
}

#[tokio::test]
async fn an_identical_value_is_a_noop_and_other_fields_are_ignored() {
    let f = Fixture::new().await;
    let before = f
        .call(Method::GET, &format!("/api/v1/topics/{}", f.topic), None)
        .await;
    f.h.set_time(time::macros::datetime!(2026-11-09 08:00:00 UTC));
    let r = f
        .patch(json!({
            "tutoring_mode": "socratic",
            "target_level": 4,
            "completion": "completed",
            "skills_state": "confirmed",
            "last_check_via": "chat",
            "language": "en",
        }))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body, before.body);
}

#[tokio::test]
async fn invalid_tutoring_values_are_422_with_the_field() {
    let f = Fixture::new().await;
    for (body, expected) in [
        (
            json!({ "tutoring_mode": "zen" }),
            vec![("tutoring_mode", "invalid")],
        ),
        (
            json!({ "tutoring_mode": null }),
            vec![("tutoring_mode", "invalid")],
        ),
        (
            json!({ "tutoring_mode": "" }),
            vec![("tutoring_mode", "invalid")],
        ),
        (
            json!({ "target_level": 3 }),
            vec![("target_level", "invalid")],
        ),
        (
            json!({ "target_level": 6 }),
            vec![("target_level", "invalid")],
        ),
        (
            json!({ "target_level": 0 }),
            vec![("target_level", "invalid")],
        ),
        (
            json!({ "target_level": -4 }),
            vec![("target_level", "invalid")],
        ),
        (
            json!({ "target_level": 260 }),
            vec![("target_level", "invalid")],
        ),
        (
            json!({ "target_level": 4.5 }),
            vec![("target_level", "invalid")],
        ),
        (
            json!({ "target_level": null }),
            vec![("target_level", "invalid")],
        ),
        (
            json!({ "tutoring_mode": "zen", "target_level": 9, "title": "  " }),
            vec![
                ("title", "empty"),
                ("tutoring_mode", "invalid"),
                ("target_level", "invalid"),
            ],
        ),
    ] {
        assert_validation(&f.patch(body).await, &expected);
    }
    // A wrong JSON type has no details, like any other field.
    let r = f.patch(json!({ "target_level": "5" })).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["error"]["details"], Value::Null);
    let r = f.patch(json!({ "tutoring_mode": 1 })).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["error"]["details"], Value::Null);
    // Nothing was applied by the rejected requests.
    let topic = f
        .call(Method::GET, &format!("/api/v1/topics/{}", f.topic), None)
        .await;
    assert_eq!(topic.body["tutoring_mode"], "socratic");
    assert_eq!(topic.body["target_level"], 4);
}

#[tokio::test]
async fn tutoring_fields_are_ignored_at_creation() {
    let h = Harness::new(vec![]).await;
    let folder = h.folder(TOKEN, "F").await;
    let r = h
        .request(
            Some(TOKEN),
            Method::POST,
            &format!("/api/v1/folders/{folder}/topics"),
            Some(json!({ "title": "Rust", "tutoring_mode": "standard", "target_level": 5 })),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(r.body["tutoring_mode"], "socratic");
    assert_eq!(r.body["target_level"], 4);
}

// ------------------------------------------------------------ next step

fn next_step_path(topic: &str) -> String {
    format!("/api/v1/topics/{topic}/next-step")
}

#[tokio::test]
async fn next_step_has_the_fields_of_the_contract() {
    let f = Fixture::new().await;
    f.seed(SkillsState::Confirmed).await;
    let r = f.call(Method::GET, &next_step_path(&f.topic), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(
        r.body,
        json!({
            "kind": "diagnostic",
            "reason": "branch_start",
            "branch_key": "main",
            "skill_key": null,
            "lesson_id": null,
            "job_id": null,
            "available_at": null,
            "due_count": null,
            "via": ["chat", "lesson"],
            "default_via": null,
        })
    );
}

#[tokio::test]
async fn next_step_of_a_proposed_map_and_of_a_standard_topic() {
    let f = Fixture::new().await;
    f.seed(SkillsState::Proposed).await;
    let r = f.call(Method::GET, &next_step_path(&f.topic), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["kind"], "confirm_skills");
    assert_eq!(r.body["reason"], "skills_to_confirm");
    assert_eq!(r.body["via"], json!([]));

    let patch = f.patch(json!({ "tutoring_mode": "standard" })).await;
    assert_eq!(patch.status, StatusCode::OK, "{}", patch.body);
    let r = f.call(Method::GET, &next_step_path(&f.topic), None).await;
    assert_eq!(r.body["kind"], "unguided");
    assert_eq!(r.body["reason"], "standard_mode");
    assert_eq!(r.body["via"], json!([]));
    assert_eq!(r.body["default_via"], Value::Null);
}

#[tokio::test]
async fn next_step_without_active_skills_is_a_409() {
    let f = Fixture::new().await;
    f.seed(SkillsState::Confirmed).await;
    let skills = SqliteSkillRepository::new(f.h.pool.clone());
    for branch in skills.branches(UserId::OWNER, f.id()).await.unwrap() {
        for mut skill in branch.skills {
            skill.status = domain::SkillStatus::Retired;
            skills
                .update_skill(UserId::OWNER, f.id(), &skill)
                .await
                .unwrap();
        }
    }
    let r = f.call(Method::GET, &next_step_path(&f.topic), None).await;
    assert_error(&r, StatusCode::CONFLICT, "no_active_skills");
}

#[tokio::test]
async fn next_step_of_another_users_topic_is_a_404() {
    let f = Fixture::new().await;
    f.seed(SkillsState::Confirmed).await;
    let other = f.h.user("other", false).await;
    let r =
        f.h.request(Some(&other), Method::GET, &next_step_path(&f.topic), None)
            .await;
    assert_error(&r, StatusCode::NOT_FOUND, "not_found");
    let r =
        f.h.request(
            Some(TOKEN),
            Method::GET,
            &next_step_path("not-a-uuid"),
            None,
        )
        .await;
    // A malformed id is the usual 400, as for the other topic routes.
    assert_error(&r, StatusCode::BAD_REQUEST, "invalid_id");
}

#[tokio::test]
async fn next_step_carries_default_via_when_the_step_offers_it() {
    let f = Fixture::new().await;
    f.seed(SkillsState::Confirmed).await;
    SqliteTopicRepository::new(f.h.pool.clone())
        .update_last_check_via(UserId::OWNER, f.id(), domain::CheckVia::Lesson)
        .await
        .unwrap();
    let r = f.call(Method::GET, &next_step_path(&f.topic), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["kind"], "diagnostic");
    assert_eq!(r.body["via"], json!(["chat", "lesson"]));
    assert_eq!(r.body["default_via"], "lesson");
}

#[tokio::test]
async fn next_step_waits_for_a_lesson_being_generated() {
    let f = Fixture::new().await;
    f.seed(SkillsState::Confirmed).await;
    let job = domain::Job::queued(
        domain::JobId::new(uuid::Uuid::from_u128(4242)),
        f.id(),
        domain::JobKind::LessonGeneration,
        time::macros::datetime!(2026-11-29 10:00:00 UTC),
    );
    infrastructure::SqliteJobRepository::new(f.h.pool.clone())
        .insert(&job)
        .await
        .unwrap();
    let r = f.call(Method::GET, &next_step_path(&f.topic), None).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["kind"], "wait");
    assert_eq!(r.body["reason"], "lesson_generating");
    assert_eq!(r.body["job_id"], job.id.to_string());
    assert_eq!(r.body["via"], json!([]));
}

// ------------------------------------------------------ next-step start

impl Fixture {
    fn start_path(&self) -> String {
        format!("/api/v1/topics/{}/next-step/start", self.topic)
    }

    async fn start(&self, body: Value) -> Res {
        self.call(Method::POST, &self.start_path(), Some(body))
            .await
    }

    async fn lessons(&self) -> Res {
        self.call(
            Method::POST,
            &format!("/api/v1/topics/{}/lessons", self.topic),
            Some(json!({})),
        )
        .await
    }

    /// The state a topic has after the mission and the research.
    async fn make_ready(&self) {
        let at = "2026-11-09T14:00:00.000Z";
        self.h
            .sql(
                "UPDATE topics SET state = 'ready' WHERE id = ?",
                &[&self.topic],
            )
            .await;
        self.h
            .sql(
                "INSERT INTO missions (topic_id, version, status, why, success_criteria, \
                 mission_constraints, out_of_scope, created_at, confirmed_at) \
                 VALUES (?, 1, 'confirmed', 'w', '[\"c\"]', '[]', '[]', ?, ?)",
                &[&self.topic, at, at],
            )
            .await;
    }

    async fn branch_status(&self, status: domain::BranchStatus) {
        SqliteSkillRepository::new(self.h.pool.clone())
            .set_branch_status(
                UserId::OWNER,
                self.id(),
                &SkillKey::parse("main").unwrap(),
                status,
            )
            .await
            .unwrap();
    }

    /// Confirmed map, ready topic, branch started: the next step is a lesson.
    async fn on_a_lesson_step(&self) {
        self.seed(SkillsState::Confirmed).await;
        self.make_ready().await;
        self.branch_status(domain::BranchStatus::Learning).await;
    }
}

fn lesson_body() -> Value {
    json!({"kind": "lesson", "branch_key": "main", "via": "lesson"})
}

#[tokio::test]
async fn starting_the_lesson_step_answers_202_with_the_job_and_saves_the_via() {
    let f = Fixture::new().await;
    f.on_a_lesson_step().await;
    let r = f.start(lesson_body()).await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.body);
    assert_eq!(r.body["via"], "lesson");
    assert_eq!(r.body["job"]["kind"], "lesson_generation");
    assert_eq!(r.body["job"]["status"], "queued");
    assert_eq!(r.body["job"]["topic_id"], f.topic.as_str());
    let topic = f
        .call(Method::GET, &format!("/api/v1/topics/{}", f.topic), None)
        .await;
    assert_eq!(topic.body["last_check_via"], "lesson");
    // The job is now the step: a second start is not the next step.
    let r = f.start(lesson_body()).await;
    assert_error(&r, StatusCode::CONFLICT, "not_next_step");
    let step = f.call(Method::GET, &next_step_path(&f.topic), None).await;
    assert_eq!(step.body["kind"], "wait");
}

#[tokio::test]
async fn start_validates_the_body_and_the_kind_before_anything_else() {
    let f = Fixture::new().await;
    f.on_a_lesson_step().await;
    let r = f.start(json!({"kind": "nope"})).await;
    assert_validation(&r, &[("kind", "invalid")]);
    let r = f.start(json!({})).await;
    assert_validation(&r, &[("kind", "invalid")]);
    let r = f
        .start(json!({"kind": "lesson", "branch_key": 3, "via": "mail"}))
        .await;
    assert_validation(&r, &[("branch_key", "invalid"), ("via", "invalid")]);
    for kind in ["confirm_skills", "reviews", "wait", "completed", "unguided"] {
        let r = f.start(json!({"kind": kind})).await;
        assert_validation(&r, &[("kind", "invalid")]);
    }
    // A malformed request beats a conflict that would also apply.
    let skills = SqliteSkillRepository::new(f.h.pool.clone());
    for branch in skills.branches(UserId::OWNER, f.id()).await.unwrap() {
        for mut skill in branch.skills {
            skill.status = domain::SkillStatus::Retired;
            skills
                .update_skill(UserId::OWNER, f.id(), &skill)
                .await
                .unwrap();
        }
    }
    let r = f.start(json!({"kind": "wait"})).await;
    assert_validation(&r, &[("kind", "invalid")]);
    let r = f.start(lesson_body()).await;
    assert_error(&r, StatusCode::CONFLICT, "no_active_skills");
}

#[tokio::test]
async fn start_refuses_what_is_not_the_next_step_and_what_is_not_built_yet() {
    let f = Fixture::new().await;
    f.on_a_lesson_step().await;
    for body in [
        json!({"kind": "diagnostic", "branch_key": "main"}),
        json!({"kind": "lesson", "branch_key": "other", "via": "lesson"}),
        json!({"kind": "lesson", "branch_key": "main", "via": "chat"}),
    ] {
        let r = f.start(body).await;
        assert_error(&r, StatusCode::CONFLICT, "not_next_step");
    }
    // A diagnostic that is the step: as a lesson it queues a job; in chat it
    // opens a session (tests/tutor_sessions.rs).
    f.branch_status(domain::BranchStatus::NotStarted).await;
    let r = f
        .start(json!({"kind": "diagnostic", "branch_key": "main", "via": "lesson"}))
        .await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.body);
    assert_eq!(r.body["job"]["kind"], "lesson_generation");
}

#[tokio::test]
async fn start_in_standard_mode_only_takes_an_unlocked_final_assessment() {
    let f = Fixture::new().await;
    f.on_a_lesson_step().await;
    let patch = f.patch(json!({"tutoring_mode": "standard"})).await;
    assert_eq!(patch.status, StatusCode::OK, "{}", patch.body);
    let r = f.start(lesson_body()).await;
    assert_error(&r, StatusCode::CONFLICT, "assessment_locked");
    let fin = json!({"kind": "final_assessment", "via": "chat"});
    let r = f.start(fin.clone()).await;
    assert_error(&r, StatusCode::CONFLICT, "assessment_locked");
    let map = f.call(Method::GET, &f.skills_path(), None).await;
    assert_eq!(map.body["final_assessment"]["status"], "locked");
    for key in ["a", "b", "c", "d"] {
        f.set_level(key, 4).await;
    }
    let map = f.call(Method::GET, &f.skills_path(), None).await;
    assert_eq!(
        map.body["final_assessment"],
        json!({"status": "available", "available_at": null})
    );
    // In chat the unlocked final assessment opens a session that is preparing.
    let r = f.start(fin).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(r.body["via"], "chat");
    assert_eq!(r.body["session"]["assessment_kind"], "final");
    assert_eq!(r.body["session"]["status"], "preparing");
}

#[tokio::test]
async fn the_socratic_map_unlocks_the_final_assessment_only_with_every_branch_passed() {
    let f = Fixture::new().await;
    f.on_a_lesson_step().await;
    for key in ["a", "b", "c", "d"] {
        f.set_level(key, 4).await;
    }
    let status = || async {
        f.call(Method::GET, &f.skills_path(), None).await.body["final_assessment"]["status"].clone()
    };
    assert_eq!(status().await, "locked");
    f.branch_status(domain::BranchStatus::Passed).await;
    assert_eq!(status().await, "available");
    let r = f
        .start(json!({"kind": "final_assessment", "via": "lesson"}))
        .await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.body);
    assert_eq!(r.body["via"], "lesson");
    assert_eq!(r.body["job"]["kind"], "lesson_generation");
}

#[tokio::test]
async fn the_lesson_request_follows_the_next_step_in_socratic_mode_only() {
    let f = Fixture::new().await;
    f.on_a_lesson_step().await;
    // The step is a diagnostic: refused.
    f.branch_status(domain::BranchStatus::NotStarted).await;
    let r = f.lessons().await;
    assert_error(&r, StatusCode::CONFLICT, "not_next_step");
    // Standard mode has no constraint.
    f.patch(json!({"tutoring_mode": "standard"})).await;
    let r = f.lessons().await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.body);

    // Socratic and the step is a lesson: allowed.
    let g = Fixture::new().await;
    g.on_a_lesson_step().await;
    let r = g.lessons().await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.body);
}

#[tokio::test]
async fn start_of_another_users_topic_is_a_404_before_the_body() {
    let f = Fixture::new().await;
    f.on_a_lesson_step().await;
    let other = f.h.user("other", false).await;
    let r =
        f.h.request(
            Some(&other),
            Method::POST,
            &f.start_path(),
            Some(json!({"kind": "nope"})),
        )
        .await;
    assert_error(&r, StatusCode::NOT_FOUND, "not_found");
}

#[tokio::test]
async fn the_lesson_request_needs_the_confirmed_decomposition_in_socratic_mode() {
    let f = Fixture::new().await;
    f.seed(SkillsState::Proposed).await;
    f.make_ready().await;
    let r = f.lessons().await;
    assert_error(&r, StatusCode::CONFLICT, "skills_not_confirmed");
    // Standard mode has no constraint.
    f.patch(json!({"tutoring_mode": "standard"})).await;
    let r = f.lessons().await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.body);
}
