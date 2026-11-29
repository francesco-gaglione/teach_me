//! End-to-end tests of the skill map and the tutoring settings of a topic
//! (`docs/contracts/skills.md` §3-§5, §10; `folders-topics.md` §1-§3), over the
//! real router and SQLite, in process.

mod common;

use axum::http::{Method, StatusCode};
use common::TOKEN;
use common::harness::{Harness, Res};
use domain::{
    SkillDraft, SkillKey, SkillLevel, SkillRepository, SkillTree, SkillsStamps, SkillsState,
    TopicId, TopicRepository, TopicTitle, UserId,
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
