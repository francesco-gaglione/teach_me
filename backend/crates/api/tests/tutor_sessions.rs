//! End-to-end tests of the Tutor sessions (`docs/contracts/chat.md` §6.1) and of
//! `next-step/start` in chat (`skills.md` §10), over the real router and SQLite.

mod common;

use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::harness::{Harness, Res};
use common::{Step, TOKEN};
use domain::{
    BranchStatus, SkillDraft, SkillKey, SkillRepository, SkillTree, SkillsStamps, SkillsState,
    TopicId, TopicRepository, TopicTitle, UserId,
};
use futures_util::StreamExt;
use infrastructure::{SqliteSkillRepository, SqliteTopicRepository};
use serde_json::{Value, json};
use tower::ServiceExt;

fn draft(key: &str) -> SkillDraft {
    SkillDraft {
        key: key.into(),
        name: format!("Skill {key}"),
        description: format!("What {key} is"),
    }
}

struct Fixture {
    h: Harness,
    topic: String,
}

impl Fixture {
    async fn new() -> Self {
        Self::with_scripts(vec![]).await
    }

    async fn with_scripts(scripts: Vec<Vec<Step>>) -> Self {
        Self::with_options(scripts, api::state::AppOptions::default()).await
    }

    async fn with_options(scripts: Vec<Vec<Step>>, mut options: api::state::AppOptions) -> Self {
        options.chat.flush_interval = Duration::ZERO;
        let h = Harness::with_options(scripts, options).await;
        let folder = h.folder(TOKEN, "F").await;
        let topic = h.topic(TOKEN, &folder, "Rust").await;
        Self { h, topic }
    }

    fn id(&self) -> TopicId {
        TopicId::new(self.topic.parse().unwrap())
    }

    fn path(&self, tail: &str) -> String {
        format!("/api/v1/topics/{}{tail}", self.topic)
    }

    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> Res {
        self.h.request(Some(TOKEN), method, path, body).await
    }

    async fn open(&self, opened_from: &str) -> Res {
        self.call(
            Method::POST,
            &self.path("/tutor-sessions"),
            Some(json!({ "opened_from": opened_from })),
        )
        .await
    }

    async fn send(&self, text: &str) -> Res {
        self.call(
            Method::POST,
            &self.path("/messages"),
            Some(json!({ "text": text })),
        )
        .await
    }

    async fn current(&self) -> Res {
        self.call(Method::GET, &self.path("/tutor-sessions/current"), None)
            .await
    }

    async fn abandon(&self, id: &str) -> Res {
        self.call(
            Method::POST,
            &self.path(&format!("/tutor-sessions/{id}/abandon")),
            Some(json!({})),
        )
        .await
    }

    async fn start(&self, body: Value) -> Res {
        self.call(Method::POST, &self.path("/next-step/start"), Some(body))
            .await
    }

    /// A ready topic with a confirmed mission and a confirmed map of four
    /// skills, every one at level 3 so a surprise candidate exists. The
    /// branch is started: the next step is a lesson.
    async fn learning(&self) {
        let title = TopicTitle::parse("Rust").unwrap();
        let tree = SkillTree::flat(&title, ["a", "b", "c", "d"].map(draft).to_vec()).unwrap();
        let skills = SqliteSkillRepository::new(self.h.pool.clone());
        skills
            .replace_tree(UserId::OWNER, self.id(), tree.branches())
            .await
            .unwrap();
        let at = time::macros::datetime!(2026-11-08 10:00:00 UTC);
        let stamps = SkillsStamps {
            version: Some(1),
            proposed_at: Some(at),
            confirmed_at: Some(at),
        };
        assert!(
            SqliteTopicRepository::new(self.h.pool.clone())
                .transition_skills_state(
                    UserId::OWNER,
                    self.id(),
                    SkillsState::None,
                    SkillsState::Confirmed,
                    stamps,
                    at
                )
                .await
                .unwrap()
        );
        self.h
            .sql(
                "UPDATE topics SET state = 'ready', tutoring_mode = 'socratic' WHERE id = ?",
                &[&self.topic],
            )
            .await;
        self.mission().await;
        skills
            .set_branch_status(
                UserId::OWNER,
                self.id(),
                &SkillKey::parse("main").unwrap(),
                BranchStatus::Learning,
            )
            .await
            .unwrap();
        self.each_skill(|s| {
            s.level = domain::SkillLevel::new(3).unwrap();
            s.peak_level = s.level;
        })
        .await;
    }

    async fn mission(&self) {
        let at = "2026-11-09T14:00:00.000Z";
        self.h
            .sql(
                "INSERT INTO missions (topic_id, version, status, why, success_criteria, \
                 mission_constraints, out_of_scope, created_at, confirmed_at) \
                 VALUES (?, 1, 'confirmed', 'w', '[\"c\"]', '[]', '[]', ?, ?)",
                &[&self.topic, at, at],
            )
            .await;
    }

    async fn each_skill(&self, change: impl Fn(&mut domain::Skill)) {
        let skills = SqliteSkillRepository::new(self.h.pool.clone());
        let branches = skills.branches(UserId::OWNER, self.id()).await.unwrap();
        for mut skill in branches.into_iter().flat_map(|b| b.skills) {
            change(&mut skill);
            skills
                .update_skill(UserId::OWNER, self.id(), &skill)
                .await
                .unwrap();
        }
    }

    async fn branch_status(&self, status: BranchStatus) {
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
}

fn assert_error(r: &Res, status: StatusCode, code: &str) {
    assert_eq!(r.status, status, "{}", r.body);
    assert_eq!(r.body["error"]["code"], code, "{}", r.body);
}

fn assert_validation(r: &Res, field: &str) {
    assert_error(r, StatusCode::UNPROCESSABLE_ENTITY, "validation_failed");
    assert_eq!(
        r.body["error"]["details"],
        json!([{ "field": field, "issue": "invalid" }]),
        "{}",
        r.body
    );
}

/// The keys of a `TutorSession` (chat.md §6.1), nothing more: the internal
/// fields are not shown.
fn assert_shape(session: &Value) {
    let mut keys: Vec<&str> = session
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "assessment_kind",
            "branch_key",
            "created_at",
            "finished_at",
            "id",
            "mode",
            "opened_from",
            "preparation_job_id",
            "result",
            "status",
            "topic_id"
        ]
    );
}

// ------------------------------------------------------------ opening

#[tokio::test]
async fn a_topic_without_a_mission_opens_an_interview_with_201() {
    let f = Fixture::new().await;
    let r = f.open("ask_agent").await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_shape(&r.body);
    assert_eq!(r.body["mode"], "interview");
    assert_eq!(r.body["status"], "active");
    assert_eq!(r.body["opened_from"], "ask_agent");
    assert_eq!(r.body["topic_id"], f.topic.as_str());
    assert_eq!(r.body["assessment_kind"], Value::Null);
    assert_eq!(r.body["branch_key"], Value::Null);
    assert_eq!(r.body["result"], Value::Null);
    assert_eq!(r.body["finished_at"], Value::Null);
}

#[tokio::test]
async fn opening_the_topic_with_a_candidate_offers_a_surprise_and_otherwise_free() {
    let f = Fixture::new().await;
    f.learning().await;
    let r = f.open("topic").await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(r.body["mode"], "surprise");
    // Ask-agent and talk-to-tutor are always free.
    let g = Fixture::new().await;
    g.learning().await;
    for from in ["ask_agent", "talk_to_tutor"] {
        let r = g.open(from).await;
        assert_eq!(r.body["mode"], "free", "{from}: {}", r.body);
    }
    // No candidate: free even from the topic.
    let h = Fixture::new().await;
    h.learning().await;
    h.each_skill(|s| {
        s.level = domain::SkillLevel::new(1).unwrap();
        s.peak_level = s.level;
    })
    .await;
    assert_eq!(h.open("topic").await.body["mode"], "free");
}

#[tokio::test]
async fn opening_validates_the_body_after_the_topic() {
    let f = Fixture::new().await;
    for body in [
        json!({}),
        json!({"opened_from": "nowhere"}),
        json!({"opened_from": 3}),
        // Only next-step/start opens a session from the next step.
        json!({"opened_from": "next_step"}),
    ] {
        let r = f
            .call(Method::POST, &f.path("/tutor-sessions"), Some(body))
            .await;
        assert_validation(&r, "opened_from");
    }
    let r = f
        .call(
            Method::POST,
            "/api/v1/topics/00000000-0000-7000-8000-000000000999/tutor-sessions",
            Some(json!({"nope": 1})),
        )
        .await;
    assert_error(&r, StatusCode::NOT_FOUND, "not_found");
}

#[tokio::test]
async fn a_second_opening_replaces_a_free_session() {
    let f = Fixture::new().await;
    f.learning().await;
    let first = f.open("ask_agent").await;
    let second = f.open("talk_to_tutor").await;
    assert_eq!(second.status, StatusCode::CREATED, "{}", second.body);
    assert_ne!(first.body["id"], second.body["id"]);
    let current = f.current().await;
    assert_eq!(current.status, StatusCode::OK, "{}", current.body);
    assert_eq!(current.body["id"], second.body["id"]);
    // The first one was finished, not deleted: abandoning it is a conflict.
    let id = first.body["id"].as_str().unwrap();
    assert_error(&f.abandon(id).await, StatusCode::CONFLICT, "conflict");
}

// ------------------------------------------------- current and abandon

#[tokio::test]
async fn current_is_a_404_without_a_session_and_a_200_with_one() {
    let f = Fixture::new().await;
    assert_error(&f.current().await, StatusCode::NOT_FOUND, "not_found");
    let opened = f.open("ask_agent").await;
    let r = f.current().await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_shape(&r.body);
    assert_eq!(r.body["id"], opened.body["id"]);
}

#[tokio::test]
async fn a_session_idle_for_a_day_is_abandoned_when_read() {
    let f = Fixture::new().await;
    let opened = f.open("ask_agent").await;
    f.h.set_time(common::harness::T0 + time::Duration::hours(24) + time::Duration::seconds(1));
    assert_error(&f.current().await, StatusCode::NOT_FOUND, "not_found");
    // The session stays, closed.
    let id = opened.body["id"].as_str().unwrap();
    assert_error(&f.abandon(id).await, StatusCode::CONFLICT, "conflict");
}

#[tokio::test]
async fn abandon_answers_the_session_and_a_second_one_is_a_409() {
    let f = Fixture::new().await;
    let opened = f.open("ask_agent").await;
    let id = opened.body["id"].as_str().unwrap().to_owned();
    let r = f.abandon(&id).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_shape(&r.body);
    assert_eq!(r.body["status"], "abandoned");
    assert_ne!(r.body["finished_at"], Value::Null);
    assert_error(&f.abandon(&id).await, StatusCode::CONFLICT, "conflict");
    assert_error(&f.current().await, StatusCode::NOT_FOUND, "not_found");
    // Unknown id, and a malformed one.
    assert_error(
        &f.abandon("00000000-0000-7000-8000-000000000999").await,
        StatusCode::NOT_FOUND,
        "not_found",
    );
    let r = f.abandon("not-an-id").await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.body);
}

#[tokio::test]
async fn a_session_of_another_topic_cannot_be_abandoned() {
    let f = Fixture::new().await;
    let opened = f.open("ask_agent").await;
    let folder = f.h.folder(TOKEN, "G").await;
    let other = f.h.topic(TOKEN, &folder, "Other").await;
    let r = f
        .call(
            Method::POST,
            &format!(
                "/api/v1/topics/{other}/tutor-sessions/{}/abandon",
                opened.body["id"].as_str().unwrap()
            ),
            Some(json!({})),
        )
        .await;
    assert_error(&r, StatusCode::NOT_FOUND, "not_found");
    assert_eq!(f.current().await.status, StatusCode::OK);
}

#[tokio::test]
async fn another_users_topic_and_sessions_are_not_found() {
    let f = Fixture::new().await;
    let opened = f.open("ask_agent").await;
    let id = opened.body["id"].as_str().unwrap().to_owned();
    let other = f.h.user("other", true).await;
    let request = |method, tail: String, body| {
        let path = f.path(&tail);
        let h = &f.h;
        let other = other.clone();
        async move { h.request(Some(&other), method, &path, body).await }
    };
    let r = request(
        Method::POST,
        "/tutor-sessions".into(),
        Some(json!({"opened_from": "ask_agent"})),
    )
    .await;
    assert_error(&r, StatusCode::NOT_FOUND, "not_found");
    let r = request(Method::GET, "/tutor-sessions/current".into(), None).await;
    assert_error(&r, StatusCode::NOT_FOUND, "not_found");
    let r = request(
        Method::POST,
        format!("/tutor-sessions/{id}/abandon"),
        Some(json!({})),
    )
    .await;
    assert_error(&r, StatusCode::NOT_FOUND, "not_found");
    // The owner's session is untouched.
    assert_eq!(f.current().await.body["status"], "active");
}

// ------------------------------------------------------ next-step start

fn diagnostic_body() -> Value {
    json!({"kind": "diagnostic", "branch_key": "main", "via": "chat"})
}

#[tokio::test]
async fn a_diagnostic_in_chat_answers_201_with_the_session_and_saves_the_via() {
    let f = Fixture::new().await;
    f.learning().await;
    f.branch_status(BranchStatus::NotStarted).await;
    let r = f.start(diagnostic_body()).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(r.body["via"], "chat");
    assert_shape(&r.body["session"]);
    assert_eq!(r.body["session"]["mode"], "diagnostic");
    assert_eq!(r.body["session"]["opened_from"], "next_step");
    assert_eq!(r.body["session"]["branch_key"], "main");
    let topic = f.call(Method::GET, &f.path(""), None).await;
    assert_eq!(topic.body["last_check_via"], "chat");
    // It is the current session, and opening resumes it with a 200.
    let current = f.current().await;
    assert_eq!(current.body["id"], r.body["session"]["id"]);
    let resumed = f.open("topic").await;
    assert_eq!(resumed.status, StatusCode::OK, "{}", resumed.body);
    assert_eq!(resumed.body["id"], r.body["session"]["id"]);
    // The same start again resumes the exam session it opened.
    let again = f.start(diagnostic_body()).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.body);
    assert_eq!(again.body["via"], "chat");
    assert_eq!(again.body["session"]["id"], r.body["session"]["id"]);
    // Another step's start is refused while the exam session is open.
    f.each_skill(|s| {
        s.recheck_due_at = Some(time::macros::datetime!(2026-11-01 10:00:00 UTC));
    })
    .await;
    let other = f
        .start(json!({"kind": "recheck", "branch_key": "main", "via": "chat"}))
        .await;
    assert_error(&other, StatusCode::CONFLICT, "session_active");
    f.each_skill(|s| s.recheck_due_at = None).await;
    // Abandoning frees the topic for another start.
    let id = r.body["session"]["id"].as_str().unwrap();
    assert_eq!(f.abandon(id).await.status, StatusCode::OK);
    assert_eq!(f.start(diagnostic_body()).await.status, StatusCode::CREATED);
}

#[tokio::test]
async fn a_recheck_in_chat_opens_a_surprise_session() {
    let f = Fixture::new().await;
    f.learning().await;
    let due = time::macros::datetime!(2026-11-01 10:00:00 UTC);
    let first = std::cell::Cell::new(true);
    f.each_skill(|s| {
        if first.replace(false) {
            s.recheck_due_at = Some(due);
        }
    })
    .await;
    let step = f.call(Method::GET, &f.path("/next-step"), None).await;
    assert_eq!(step.body["kind"], "recheck", "{}", step.body);
    let r = f
        .start(json!({"kind": "recheck", "branch_key": "main", "via": "chat"}))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(r.body["via"], "chat");
    assert_eq!(r.body["session"]["mode"], "surprise");
    assert_eq!(r.body["session"]["opened_from"], "next_step");
    // A recheck session is an exam session: it is resumed.
    let resumed = f.open("topic").await;
    assert_eq!(resumed.status, StatusCode::OK, "{}", resumed.body);
    assert_eq!(resumed.body["id"], r.body["session"]["id"]);
}

/// Issue #97: the Lessons card pressed twice. The second press used to be a
/// 409 on the very session the first one opened; now it resumes it, and once
/// the answer is graded the recheck is no longer the step.
#[tokio::test]
async fn pressing_the_recheck_twice_resumes_its_session_until_it_is_graded() {
    let f = Fixture::new().await;
    f.learning().await;
    let first = std::cell::Cell::new(true);
    f.each_skill(|s| {
        if first.replace(false) {
            s.recheck_due_at = Some(time::macros::datetime!(2026-11-01 10:00:00 UTC));
        }
    })
    .await;
    let body = json!({"kind": "recheck", "branch_key": "main", "via": "chat"});
    let started = f.start(body.clone()).await;
    assert_eq!(started.status, StatusCode::CREATED, "{}", started.body);
    let step = f.call(Method::GET, &f.path("/next-step"), None).await;
    assert_eq!(step.body["kind"], "recheck", "{}", step.body);

    let again = f.start(body).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.body);
    assert_eq!(again.body["via"], "chat");
    assert_eq!(again.body["session"]["id"], started.body["session"]["id"]);

    // The learner answers the question of the session and it is graded.
    let mut stream = Stream::open(&f).await;
    let question = asked_surprise(&f, &mut stream).await;
    f.h.set_time(common::harness::T0 + time::Duration::minutes(1));
    f.h.llm.push(vec![Step::Tool {
        id: "tu_2",
        name: "grade_answer",
        input: json!({"slot_id": question["slot_id"], "question_text": "Cosa succede dopo un move?"}),
    }]);
    f.h.llm.push(grader_says("correct"));
    f.h.llm.push(vec![Step::Delta("Esatto.")]);
    assert_eq!(
        f.send("Il valore si sposta").await.status,
        StatusCode::ACCEPTED
    );
    streamed_reply(&mut stream).await;

    let step = f.call(Method::GET, &f.path("/next-step"), None).await;
    assert_ne!(step.body["kind"], "recheck", "{}", step.body);
}

#[tokio::test]
async fn a_start_in_chat_finishes_a_free_session_it_finds() {
    let f = Fixture::new().await;
    f.learning().await;
    f.branch_status(BranchStatus::NotStarted).await;
    let free = f.open("ask_agent").await;
    let r = f.start(diagnostic_body()).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_ne!(r.body["session"]["id"], free.body["id"]);
    let id = free.body["id"].as_str().unwrap();
    assert_error(&f.abandon(id).await, StatusCode::CONFLICT, "conflict");
}

/// Every skill at level 4 (the target), so an assessment is unlocked.
async fn at_target(f: &Fixture) {
    f.each_skill(|s| {
        s.level = domain::SkillLevel::new(4).unwrap();
        s.peak_level = s.level;
    })
    .await;
}

#[tokio::test]
async fn a_branch_assessment_in_chat_answers_201_active_and_a_final_one_preparing() {
    let f = Fixture::new().await;
    f.learning().await;
    at_target(&f).await;
    let r = f
        .start(json!({"kind": "branch_assessment", "branch_key": "main", "via": "chat"}))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(r.body["via"], "chat");
    let session = &r.body["session"];
    assert_shape(session);
    assert_eq!(session["mode"], "assessment");
    assert_eq!(session["assessment_kind"], "branch");
    assert_eq!(session["branch_key"], "main");
    assert_eq!(session["status"], "active");
    assert_eq!(f.current().await.body["id"], session["id"]);
    // The exam session is open: the same start resumes it.
    let again = f
        .start(json!({"kind": "branch_assessment", "branch_key": "main", "via": "chat"}))
        .await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.body);
    assert_eq!(again.body["session"]["id"], session["id"]);
}

#[tokio::test]
async fn a_final_assessment_in_chat_answers_201_preparing() {
    let f = Fixture::new().await;
    f.learning().await;
    at_target(&f).await;
    f.branch_status(BranchStatus::Passed).await;
    let r = f
        .start(json!({"kind": "final_assessment", "via": "chat"}))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(r.body["session"]["assessment_kind"], "final");
    assert_eq!(r.body["session"]["status"], "preparing");
    let jobs = f.call(Method::GET, &f.path("/jobs"), None).await;
    assert!(
        jobs.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|j| j["kind"] == "assessment_preparation"),
        "{}",
        jobs.body
    );
}

#[tokio::test]
async fn a_final_assessment_session_carries_its_job_id_for_life() {
    let f = Fixture::new().await;
    f.learning().await;
    at_target(&f).await;
    f.branch_status(BranchStatus::Passed).await;
    let r = f
        .start(json!({"kind": "final_assessment", "via": "chat"}))
        .await;
    let session = &r.body["session"];
    assert_shape(session);
    let job_id = session["preparation_job_id"].as_str().unwrap().to_owned();
    let jobs = f.call(Method::GET, &f.path("/jobs"), None).await;
    let job = jobs.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["kind"] == "assessment_preparation")
        .unwrap();
    assert_eq!(job["id"], job_id);
    assert_eq!(f.current().await.body["preparation_job_id"], job_id);

    // While preparing, a message is refused before anything is stored.
    let refused = f.send("ciao").await;
    assert_error(&refused, StatusCode::CONFLICT, "session_preparing");
    let stored = f.call(Method::GET, &f.path("/messages"), None).await;
    assert_eq!(stored.body["items"], json!([]));

    // The job succeeding is simulated: the session becomes active and keeps
    // the id, and messages are accepted again.
    sqlx::query("UPDATE tutor_sessions SET status = 'active' WHERE status = 'preparing'")
        .execute(&f.h.pool)
        .await
        .unwrap();
    assert_eq!(f.current().await.body["preparation_job_id"], job_id);
    assert_eq!(f.current().await.body["status"], "active");
    assert_eq!(f.send("ciao").await.status, StatusCode::ACCEPTED);
}

#[tokio::test]
async fn a_restart_after_abandoning_a_preparing_final_adopts_the_active_job() {
    let f = Fixture::new().await;
    f.learning().await;
    at_target(&f).await;
    f.branch_status(BranchStatus::Passed).await;
    let first = f
        .start(json!({"kind": "final_assessment", "via": "chat"}))
        .await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.body);
    let first_id = first.body["session"]["id"].as_str().unwrap().to_owned();
    let job_id = first.body["session"]["preparation_job_id"].clone();
    assert_eq!(f.abandon(&first_id).await.status, StatusCode::OK);

    let second = f
        .start(json!({"kind": "final_assessment", "via": "chat"}))
        .await;
    assert_eq!(second.status, StatusCode::CREATED, "{}", second.body);
    assert_eq!(second.body["session"]["status"], "preparing");
    assert_eq!(second.body["session"]["preparation_job_id"], job_id);
    assert_ne!(second.body["session"]["id"], first_id.as_str());
}

#[tokio::test]
async fn retrying_a_failed_reply_while_the_session_is_preparing_is_refused() {
    let f = Fixture::with_scripts(vec![vec![Step::Fail(domain::llm::LlmError::RateLimited {
        retry_after: None,
    })]])
    .await;
    f.learning().await;
    at_target(&f).await;
    f.branch_status(BranchStatus::Passed).await;
    let sent = f.send("uno").await;
    let id = sent.body["assistant_message"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for _ in 0..400 {
        let r = f.call(Method::GET, &f.path("/messages"), None).await;
        if r.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["id"] == id.as_str() && m["status"] == "failed")
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let before = f.call(Method::GET, &f.path("/messages"), None).await.body;
    let r = f
        .start(json!({"kind": "final_assessment", "via": "chat"}))
        .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);

    let retry = f
        .call(
            Method::POST,
            &f.path(&format!("/messages/{id}/retry")),
            None,
        )
        .await;
    assert_error(&retry, StatusCode::CONFLICT, "session_preparing");
    let after = f.call(Method::GET, &f.path("/messages"), None).await.body;
    assert_eq!(before, after);
}

#[tokio::test]
async fn a_session_without_a_preparation_job_has_a_null_id() {
    let f = Fixture::new().await;
    let r = f.open("topic").await;
    assert_eq!(r.body["preparation_job_id"], Value::Null);
}

#[tokio::test]
async fn a_locked_assessment_in_chat_is_assessment_locked() {
    let f = Fixture::new().await;
    f.learning().await;
    for body in [
        json!({"kind": "branch_assessment", "branch_key": "main", "via": "chat"}),
        json!({"kind": "final_assessment", "via": "chat"}),
    ] {
        let r = f.start(body).await;
        assert_error(&r, StatusCode::CONFLICT, "assessment_locked");
    }
    assert_error(&f.current().await, StatusCode::NOT_FOUND, "not_found");
}

// ------------------------------------------------------------ messages

async fn wait_complete(f: &Fixture, assistant: &str) -> Value {
    for _ in 0..400 {
        let r = f.call(Method::GET, &f.path("/messages"), None).await;
        if let Some(m) = r.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == assistant && m["status"] == "complete")
        {
            return m.clone();
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the reply did not complete");
}

#[tokio::test]
async fn messages_carry_the_session_and_null_without_one() {
    let f = Fixture::with_scripts(vec![vec![Step::Delta("uno")], vec![Step::Delta("due")]]).await;
    // No session open: the contract's field is an explicit null.
    let r = f.send("ciao").await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.body);
    assert_eq!(r.body["user_message"]["session_id"], Value::Null);
    let done = wait_complete(&f, r.body["assistant_message"]["id"].as_str().unwrap()).await;
    assert_eq!(done["session_id"], Value::Null);

    let session = f.open("ask_agent").await;
    let r = f.send("ancora").await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.body);
    assert_eq!(r.body["user_message"]["session_id"], session.body["id"]);
    assert_eq!(
        r.body["assistant_message"]["session_id"],
        session.body["id"]
    );
    let done = wait_complete(&f, r.body["assistant_message"]["id"].as_str().unwrap()).await;
    assert_eq!(done["session_id"], session.body["id"]);
}

// ------------------------------------------ the opening turn of a recheck

fn recheck_body() -> Value {
    json!({"kind": "recheck", "branch_key": "main", "via": "chat"})
}

impl Fixture {
    /// The first skill's recheck is due: the next step is a recheck.
    async fn recheck_due(&self) {
        let first = std::cell::Cell::new(true);
        self.each_skill(|s| {
            if first.replace(false) {
                s.recheck_due_at = Some(time::macros::datetime!(2026-11-01 10:00:00 UTC));
            }
        })
        .await;
    }

    async fn messages(&self) -> Vec<Value> {
        let r = self.call(Method::GET, &self.path("/messages"), None).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        r.body["items"].as_array().unwrap().clone()
    }

    async fn last_check_via(&self) -> Value {
        self.call(Method::GET, &self.path(""), None).await.body["last_check_via"].clone()
    }
}

#[tokio::test]
async fn a_recheck_start_stores_the_opening_message_before_it_answers_201() {
    let f = Fixture::with_scripts(vec![vec![Step::Delta("Una domanda.")]]).await;
    f.learning().await;
    f.recheck_due().await;
    let r = f.start(recheck_body()).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    // Right after the 201 the messages already hold the opener, alone.
    let messages = f.messages().await;
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert_eq!(messages[0]["role"], "assistant");
    // The model was asked with the kickoff as its last user turn.
    for _ in 0..400 {
        if !f.h.llm.requests.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let last_role = f.h.llm.requests.lock().unwrap()[0]
        .messages
        .last()
        .unwrap()
        .role;
    assert_eq!(last_role, domain::llm::MessageRole::User);
    assert_eq!(f.last_check_via().await, "chat");

    // The same press again resumes: 200 and no second message.
    let again = f.start(recheck_body()).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.body);
    assert_eq!(again.body["session"]["id"], r.body["session"]["id"]);
    assert_eq!(f.messages().await.len(), 1);
}

#[tokio::test]
async fn a_recheck_start_without_a_key_is_refused_and_writes_nothing() {
    let f = Fixture::new().await;
    f.learning().await;
    f.recheck_due().await;
    let removed =
        f.h.request(Some(TOKEN), Method::DELETE, "/api/v1/me/llm-key", None)
            .await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.body);
    let r = f.start(recheck_body()).await;
    assert_error(&r, StatusCode::CONFLICT, "llm_key_missing");
    assert_ne!(f.current().await.status, StatusCode::OK);
    assert_eq!(f.messages().await.len(), 0);
    assert_eq!(f.last_check_via().await, Value::Null);
}

#[tokio::test]
async fn a_recheck_start_during_an_active_turn_is_refused_and_writes_nothing() {
    let f = Fixture::with_scripts(vec![vec![Step::Wait(std::sync::Arc::new(
        tokio::sync::Notify::new(),
    ))]])
    .await;
    f.learning().await;
    f.recheck_due().await;
    assert_eq!(f.send("ciao").await.status, StatusCode::ACCEPTED);
    let r = f.start(recheck_body()).await;
    assert_error(&r, StatusCode::CONFLICT, "conflict");
    assert_ne!(f.current().await.status, StatusCode::OK);
    assert_eq!(f.messages().await.len(), 2);
    assert_eq!(f.last_check_via().await, Value::Null);
}

#[tokio::test]
async fn a_diagnostic_start_creates_no_message() {
    let f = Fixture::new().await;
    f.learning().await;
    f.branch_status(BranchStatus::NotStarted).await;
    let r = f.start(diagnostic_body()).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(f.messages().await.len(), 0);
}

// ---------------------------------------------------- concurrent starts

#[tokio::test]
async fn two_concurrent_starts_of_the_same_step_make_one_session_and_resume_it() {
    let f = Fixture::new().await;
    f.learning().await;
    f.branch_status(BranchStatus::NotStarted).await;
    let (a, b) = tokio::join!(f.start(diagnostic_body()), f.start(diagnostic_body()));
    let (won, lost) = if a.status == StatusCode::CREATED {
        (a, b)
    } else {
        (b, a)
    };
    assert_eq!(won.status, StatusCode::CREATED, "{}", won.body);
    // The loser of the double tap resumes the winner's session.
    assert_eq!(lost.status, StatusCode::OK, "{}", lost.body);
    assert_eq!(lost.body["session"]["id"], won.body["session"]["id"]);
    let current = f.current().await;
    assert_eq!(current.body["id"], won.body["session"]["id"]);
}

// ------------------------------------------------------------ SSE events

/// The `session_updated` events of the stream, read as they arrive.
struct Stream {
    body: std::pin::Pin<
        Box<dyn futures_util::Stream<Item = Result<axum::body::Bytes, axum::Error>> + Send>,
    >,
    buffer: String,
}

impl Stream {
    async fn open(f: &Fixture) -> Self {
        let req = Request::builder()
            .method(Method::GET)
            .uri(f.path("/events"))
            .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
            .header(header::ACCEPT, "text/event-stream")
            .body(Body::empty())
            .unwrap();
        let res = f.h.router.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        Self {
            body: Box::pin(res.into_body().into_data_stream()),
            buffer: String::new(),
        }
    }

    /// The next frame, whatever it is: its event name and its data.
    async fn next_frame(&mut self) -> (String, Value) {
        loop {
            if let Some(end) = self.buffer.find("\n\n") {
                let raw: String = self.buffer.drain(..end + 2).collect();
                let event = raw.lines().find_map(|l| l.strip_prefix("event: "));
                let data = raw.lines().find_map(|l| l.strip_prefix("data: "));
                if let (Some(event), Some(data)) = (event, data) {
                    return (event.to_owned(), serde_json::from_str(data).unwrap());
                }
                continue;
            }
            let next = tokio::time::timeout(Duration::from_secs(5), self.body.next())
                .await
                .expect("a frame in time");
            let bytes = next.expect("the stream is open").unwrap();
            self.buffer.push_str(std::str::from_utf8(&bytes).unwrap());
        }
    }

    /// The data of the next `session_updated` frame.
    async fn next_session(&mut self) -> Value {
        loop {
            if let Some(end) = self.buffer.find("\n\n") {
                let raw: String = self.buffer.drain(..end + 2).collect();
                if raw.contains("event: session_updated") {
                    let data = raw
                        .lines()
                        .find_map(|l| l.strip_prefix("data: "))
                        .expect("a data line");
                    return serde_json::from_str(data).unwrap();
                }
                continue;
            }
            let next = tokio::time::timeout(Duration::from_secs(5), self.body.next())
                .await
                .expect("a frame in time");
            let bytes = next.expect("the stream is open").unwrap();
            self.buffer.push_str(std::str::from_utf8(&bytes).unwrap());
        }
    }
}

#[tokio::test]
async fn the_stream_announces_a_session_when_it_is_created_and_abandoned() {
    let f = Fixture::new().await;
    let mut stream = Stream::open(&f).await;
    let opened = f.open("ask_agent").await;
    let created = stream.next_session().await;
    assert_eq!(created["type"], "session_updated");
    assert_eq!(created["topic_id"], f.topic);
    assert_eq!(created["payload"]["session"], opened.body);
    assert_eq!(created["payload"]["session"]["status"], "active");

    let id = opened.body["id"].as_str().unwrap();
    let abandoned = f.abandon(id).await;
    let event = stream.next_session().await;
    assert_eq!(event["payload"]["session"], abandoned.body);
    assert_eq!(event["payload"]["session"]["status"], "abandoned");
}

#[tokio::test]
async fn the_stream_announces_the_lazy_idle_abandon() {
    let f = Fixture::new().await;
    let mut stream = Stream::open(&f).await;
    f.open("ask_agent").await;
    assert_eq!(
        stream.next_session().await["payload"]["session"]["status"],
        "active"
    );
    f.h.set_time(common::harness::T0 + time::Duration::hours(24) + time::Duration::seconds(1));
    f.current().await;
    let event = stream.next_session().await;
    assert_eq!(event["payload"]["session"]["status"], "abandoned");
}

// ------------------------------------------- tools of the session's mode

/// The result texts the model was sent back after its first reply.
fn tool_results(f: &Fixture) -> Vec<(String, bool)> {
    let requests = f.h.llm.requests.lock().unwrap();
    requests
        .iter()
        .skip(1)
        .flat_map(|r| r.messages.iter())
        .flat_map(|m| m.parts.iter())
        .filter_map(|p| match p {
            domain::llm::Part::ToolResult {
                content, is_error, ..
            } => Some((content.clone(), *is_error)),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_tool_the_mode_does_not_admit_is_refused_and_the_turn_streams_on() {
    let f = Fixture::with_scripts(vec![
        vec![
            Step::Delta("Un attimo. "),
            Step::Tool {
                id: "tu_1",
                name: "next_question",
                input: json!({}),
            },
        ],
        vec![Step::Delta("Dimmi pure.")],
    ])
    .await;
    f.learning().await;
    // `ask_agent` opens a `free` session: no exam tools.
    let session = f.open("ask_agent").await;
    assert_eq!(session.body["mode"], "free", "{}", session.body);
    let mut stream = Stream::open(&f).await;

    let sent = f.send("Interrogami").await;
    assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.body);

    let mut text = String::new();
    let completed = loop {
        let (event, data) = stream.next_frame().await;
        match event.as_str() {
            "message_delta" => text.push_str(data["payload"]["text"].as_str().unwrap_or_default()),
            "message_completed" => break data,
            "message_failed" => panic!("the turn failed: {data}"),
            _ => {}
        }
    };
    assert_eq!(text, "Un attimo. Dimmi pure.");
    assert_eq!(
        completed["payload"]["message"]["parts"],
        json!([{ "type": "text", "text": "Un attimo. Dimmi pure." }]),
        "the refusal is for the model: nothing of it reaches the app"
    );
    let results = tool_results(&f);
    assert_eq!(results.len(), 1, "{results:?}");
    assert!(results[0].1, "an error result");
    assert!(
        results[0].0.contains("next_question") && results[0].0.contains("questa modalità"),
        "{}",
        results[0].0
    );
    // The mode sections were part of that turn's context.
    let requests = f.h.llm.requests.lock().unwrap();
    let context = &requests[0].system.last().unwrap().text;
    assert!(
        context.contains("## Modalità della sessione\nfree\n"),
        "{context}"
    );
}

#[tokio::test]
async fn request_lesson_in_a_socratic_topic_follows_the_learning_path() {
    let f = Fixture::with_scripts(vec![
        vec![Step::Tool {
            id: "tu_1",
            name: "request_lesson",
            input: json!({}),
        }],
        vec![Step::Delta("Non ancora.")],
    ])
    .await;
    f.learning().await;
    // The map is confirmed but the branch is not started: the next step is not a lesson.
    f.branch_status(BranchStatus::NotStarted).await;
    f.open("ask_agent").await;
    let sent = f.send("Facciamo una lezione").await;
    assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.body);
    wait_complete(&f, sent.body["assistant_message"]["id"].as_str().unwrap()).await;

    let results = tool_results(&f);
    assert_eq!(results.len(), 1, "{results:?}");
    assert!(results[0].1);
    assert!(
        results[0].0.contains("Lezione NON avviata"),
        "{}",
        results[0].0
    );
    let jobs = f.call(Method::GET, &f.path("/jobs"), None).await;
    let queued = jobs.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|j| j["kind"] == "lesson_generation")
        .count();
    assert_eq!(queued, 0, "nothing is queued: {}", jobs.body);
}

// ------------------------------------------------- the surprise check

/// What the Grader says, as a script.
fn grader_says(verdict: &str) -> Vec<Step> {
    let text = json!({"verdict": verdict, "feedback": "Manca il perché.", "misconception": null,
        "follow_up": null, "explained": false, "points_met": null})
    .to_string();
    vec![Step::Delta(Box::leak(text.into_boxed_str()))]
}

/// The text streamed until the reply of the turn completes.
async fn streamed_reply(stream: &mut Stream) -> String {
    let mut text = String::new();
    loop {
        let (event, data) = stream.next_frame().await;
        match event.as_str() {
            "message_delta" => text.push_str(data["payload"]["text"].as_str().unwrap_or_default()),
            "message_completed" => return text,
            "message_failed" => panic!("the turn failed: {data}"),
            _ => {}
        }
    }
}

/// The JSON the model got back from each tool of the turns so far.
fn tool_json(f: &Fixture) -> Vec<Value> {
    let requests = f.h.llm.requests.lock().unwrap();
    requests
        .iter()
        .flat_map(|r| r.messages.iter())
        .flat_map(|m| m.parts.iter())
        .filter_map(|p| match p {
            domain::llm::Part::ToolResult { content, .. } => serde_json::from_str(content).ok(),
            _ => None,
        })
        .collect()
}

async fn level_of(f: &Fixture, skill: &str) -> u8 {
    SqliteSkillRepository::new(f.h.pool.clone())
        .branches(UserId::OWNER, f.id())
        .await
        .unwrap()
        .into_iter()
        .flat_map(|b| b.skills)
        .find(|s| s.key.as_str() == skill)
        .unwrap()
        .level
        .get()
}

/// Opens the Tutor on a topic with a candidate: the surprise session, then the
/// first turn, in which the Tutor asks for its question.
async fn asked_surprise(f: &Fixture, stream: &mut Stream) -> Value {
    let opened = f.open("topic").await;
    assert_eq!(opened.body["mode"], "surprise", "{}", opened.body);
    f.h.llm.push(vec![
        Step::Delta("Prima una domanda. "),
        Step::Tool {
            id: "tu_1",
            name: "next_question",
            input: json!({}),
        },
    ]);
    f.h.llm
        .push(vec![Step::Delta("Cosa succede dopo un move?")]);
    let sent = f.send("Ciao").await;
    assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.body);
    assert_eq!(
        streamed_reply(stream).await,
        "Prima una domanda. Cosa succede dopo un move?"
    );
    let results = tool_json(f);
    assert_eq!(results.len(), 1, "{results:?}");
    assert_eq!(results[0]["kind"], "surprise");
    assert_eq!(results[0]["done"], false);
    results[0].clone()
}

#[tokio::test]
async fn a_failed_surprise_check_lowers_the_skill_and_the_session_goes_on_free() {
    let f = Fixture::new().await;
    f.learning().await;
    let mut stream = Stream::open(&f).await;
    let question = asked_surprise(&f, &mut stream).await;
    let skill = question["skill"]["key"].as_str().unwrap().to_owned();
    assert_eq!(level_of(&f, &skill).await, 3);

    // The answer comes later than the question: only then it is one.
    f.h.set_time(common::harness::T0 + time::Duration::minutes(1));
    f.h.llm.push(vec![Step::Tool {
        id: "tu_2",
        name: "grade_answer",
        input: json!({"slot_id": question["slot_id"],
                      "question_text": "Cosa succede dopo un move?"}),
    }]);
    f.h.llm.push(grader_says("incorrect"));
    f.h.llm
        .push(vec![Step::Delta("Non è corretto: manca il perché.")]);
    let sent = f.send("Il valore si copia").await;
    assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.body);
    assert_eq!(
        streamed_reply(&mut stream).await,
        "Non è corretto: manca il perché."
    );
    let results = tool_json(&f);
    assert_eq!(
        results.last().unwrap(),
        &json!({"verdict": "incorrect", "reveal": true, "follow_up_allowed": false,
                "feedback": "Manca il perché."})
    );
    assert_eq!(
        level_of(&f, &skill).await,
        2,
        "a failed surprise check costs a level"
    );
    // The Grader judged in strict mode, with the question the Tutor sent.
    {
        let requests = f.h.llm.requests.lock().unwrap();
        let grader = requests
            .iter()
            .find(|r| {
                r.system
                    .last()
                    .is_some_and(|b| b.text.contains("Modalità: strict"))
            })
            .expect("a Grader request");
        assert!(
            grader
                .system
                .last()
                .unwrap()
                .text
                .contains("Il valore si copia")
        );
    }

    // The session is still open, and the next turn is a free conversation.
    let current = f.current().await;
    assert_eq!(current.body["status"], "active", "{}", current.body);
    f.h.set_time(common::harness::T0 + time::Duration::minutes(2));
    f.h.llm.push(vec![Step::Delta("Dimmi pure.")]);
    f.send("Ora una domanda mia").await;
    streamed_reply(&mut stream).await;
    let requests = f.h.llm.requests.lock().unwrap();
    let context = &requests.last().unwrap().system.last().unwrap().text;
    assert!(
        context.contains("## Modalità della sessione\nfree\n"),
        "{context}"
    );
}

#[tokio::test]
async fn a_late_grader_leaves_the_answer_pending_and_the_turn_goes_on() {
    let mut options = api::state::AppOptions::default();
    options.lessons.grader_timeout = Duration::from_millis(100);
    let f = Fixture::with_options(vec![], options).await;
    f.learning().await;
    let mut stream = Stream::open(&f).await;
    let question = asked_surprise(&f, &mut stream).await;
    let skill = question["skill"]["key"].as_str().unwrap().to_owned();

    f.h.set_time(common::harness::T0 + time::Duration::minutes(1));
    f.h.llm.push(vec![Step::Tool {
        id: "tu_2",
        name: "grade_answer",
        input: json!({"slot_id": question["slot_id"], "question_text": "Cosa succede?"}),
    }]);
    // The Grader never answers in time.
    f.h.llm.push(vec![Step::Wait(std::sync::Arc::new(
        tokio::sync::Notify::new(),
    ))]);
    f.h.llm.push(vec![Step::Delta("Proseguiamo.")]);
    f.send("Si copia").await;
    assert_eq!(streamed_reply(&mut stream).await, "Proseguiamo.");
    assert_eq!(
        tool_json(&f).last().unwrap(),
        &json!({"verdict": "pending", "reveal": true, "follow_up_allowed": false,
                "feedback": null})
    );
    assert_eq!(level_of(&f, &skill).await, 3, "no verdict, no evidence");
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM tutor_slots WHERE status = 'pending'")
            .fetch_one(&f.h.pool)
            .await
            .unwrap();
    assert_eq!(count, 1);
}

/// The `job_updated` of a `tutor_grading` job at `status`, read from the stream.
async fn grading_job_event(stream: &mut Stream, status: &str) -> Value {
    loop {
        let (event, data) = stream.next_frame().await;
        let job = &data["payload"]["job"];
        if event == "job_updated" && job["kind"] == "tutor_grading" && job["status"] == status {
            return job.clone();
        }
    }
}

#[tokio::test]
async fn closing_a_session_with_a_pending_slot_queues_the_grading_job_the_owner_can_retry() {
    let mut options = api::state::AppOptions::default();
    options.lessons.grader_timeout = Duration::from_millis(100);
    let f = Fixture::with_options(vec![], options).await;
    f.learning().await;
    let mut stream = Stream::open(&f).await;
    let question = asked_surprise(&f, &mut stream).await;
    let skill = question["skill"]["key"].as_str().unwrap().to_owned();
    f.h.set_time(common::harness::T0 + time::Duration::minutes(1));
    f.h.llm.push(vec![Step::Tool {
        id: "tu_2",
        name: "grade_answer",
        input: json!({"slot_id": question["slot_id"], "question_text": "Cosa succede?"}),
    }]);
    f.h.llm.push(vec![Step::Wait(std::sync::Arc::new(
        tokio::sync::Notify::new(),
    ))]);
    f.h.llm.push(vec![Step::Delta("Proseguiamo.")]);
    f.send("Si copia").await;
    streamed_reply(&mut stream).await;
    assert_eq!(level_of(&f, &skill).await, 3);

    // The owner removes the key, then closes the session: the job is queued
    // anyway, the work is owed.
    let removed =
        f.h.request(Some(TOKEN), Method::DELETE, "/api/v1/me/llm-key", None)
            .await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.body);
    let id = f.current().await.body["id"].as_str().unwrap().to_owned();
    assert_eq!(f.abandon(&id).await.status, StatusCode::OK);
    let announced = grading_job_event(&mut stream, "queued").await;
    let jobs = f.call(Method::GET, &f.path("/jobs"), None).await;
    let listed = jobs.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["kind"] == "tutor_grading")
        .unwrap_or_else(|| panic!("a tutor_grading job: {}", jobs.body))
        .clone();
    assert_eq!(listed["status"], "queued");
    assert_eq!(listed["id"], announced["id"]);

    // It runs and fails for the missing key; the slot stays pending.
    let runner = std::sync::Arc::new(f.h.state.job_runner(vec![(
        domain::JobKind::TutorGrading,
        f.h.state.tutor_grading_handler(),
    )]));
    assert!(runner.run_next().await.unwrap());
    let failed = grading_job_event(&mut stream, "failed").await;
    assert_eq!(failed["error"]["code"], "llm_key_missing", "{failed}");
    assert_eq!(level_of(&f, &skill).await, 3);

    // The owner adds the key and retries the job: the slot is graded.
    let put =
        f.h.request(
            Some(TOKEN),
            Method::PUT,
            "/api/v1/me/llm-key",
            Some(json!({"api_key": "sk-new"})),
        )
        .await;
    assert!(put.status.is_success(), "{}", put.body);
    f.h.llm.push(grader_says("incorrect"));
    let job_id = listed["id"].as_str().unwrap();
    let retried = f
        .call(
            Method::POST,
            &f.path(&format!("/jobs/{job_id}/retry")),
            Some(json!({})),
        )
        .await;
    assert_eq!(retried.status, StatusCode::ACCEPTED, "{}", retried.body);
    assert!(runner.run_next().await.unwrap());
    grading_job_event(&mut stream, "succeeded").await;
    let graded: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM tutor_slots WHERE status = 'graded'")
            .fetch_one(&f.h.pool)
            .await
            .unwrap();
    assert_eq!(graded, 1);
    assert_eq!(level_of(&f, &skill).await, 2, "its evidence was recorded");
}

// ------------------------------------------------------- the diagnostic

/// As [`streamed_reply`], and the `session_updated` events met on the way.
async fn streamed_turn(stream: &mut Stream) -> (String, Vec<Value>) {
    let (mut text, mut sessions) = (String::new(), Vec::new());
    loop {
        let (event, data) = stream.next_frame().await;
        match event.as_str() {
            "message_delta" => text.push_str(data["payload"]["text"].as_str().unwrap_or_default()),
            "session_updated" => sessions.push(data["payload"]["session"].clone()),
            "message_completed" => return (text, sessions),
            "message_failed" => panic!("the turn failed: {data}"),
            _ => {}
        }
    }
}

/// A turn of the diagnostic: the person writes at `minute`, the Tutor grades
/// the answer (if `graded` is a verdict) and asks for the next question.
async fn diagnostic_turn(
    f: &Fixture,
    stream: &mut Stream,
    minute: i64,
    text: &str,
    graded: Option<(&Value, &str)>,
) -> (String, Vec<Value>) {
    f.h.set_time(common::harness::T0 + time::Duration::minutes(minute));
    if let Some((question, verdict)) = graded {
        f.h.llm.push(vec![Step::Tool {
            id: "tu_g",
            name: "grade_answer",
            input: json!({"slot_id": question["slot_id"], "question_text": "La domanda."}),
        }]);
        f.h.llm.push(grader_says(verdict));
    }
    f.h.llm.push(vec![Step::Tool {
        id: "tu_n",
        name: "next_question",
        input: json!({}),
    }]);
    f.h.llm.push(vec![Step::Delta("Ok, andiamo avanti.")]);
    let sent = f.send(text).await;
    assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.body);
    streamed_turn(stream).await
}

#[tokio::test]
async fn a_diagnostic_in_chat_runs_over_sse_places_the_skills_and_moves_the_next_step_on() {
    let f = Fixture::new().await;
    f.learning().await;
    f.branch_status(BranchStatus::NotStarted).await;
    // Two skills, none known: at most four questions.
    f.each_skill(|s| {
        s.level = domain::SkillLevel::ZERO;
        s.peak_level = s.level;
        if s.key.as_str() == "c" || s.key.as_str() == "d" {
            s.status = domain::SkillStatus::Retired;
        }
    })
    .await;
    let mut stream = Stream::open(&f).await;
    let started = f.start(diagnostic_body()).await;
    assert_eq!(started.status, StatusCode::CREATED, "{}", started.body);

    // The first turn only asks: the greeting is not an answer.
    let (_, _) = diagnostic_turn(&f, &mut stream, 1, "Ciao", None).await;
    let mut question = tool_json(&f).last().unwrap().clone();
    assert_eq!(question["kind"], "diagnostic", "{question}");
    assert_eq!(question["difficulty"], "medium");
    assert_eq!(question["skill"]["key"], "a");

    // a: medium right, hard right. b: medium wrong, easy right.
    let script = [
        ("correct", "a", "hard"),
        ("correct", "b", "medium"),
        ("incorrect", "b", "easy"),
    ];
    for (i, (verdict, next_skill, next_difficulty)) in script.iter().enumerate() {
        let minute = 2 * i64::try_from(i + 1).unwrap() + 1;
        let (_, sessions) = diagnostic_turn(
            &f,
            &mut stream,
            minute,
            "Una risposta",
            Some((&question, verdict)),
        )
        .await;
        assert!(sessions.is_empty(), "the session goes on: {sessions:?}");
        let results = tool_json(&f);
        let graded = &results[results.len() - 2];
        assert_eq!(
            graded,
            &json!({"verdict": verdict, "reveal": false, "follow_up_allowed": false,
                    "feedback": null}),
        );
        question = results.last().unwrap().clone();
        assert_eq!(question["skill"]["key"], *next_skill, "{question}");
        assert_eq!(question["difficulty"], *next_difficulty, "{question}");
    }
    // No level has moved yet, only the evidence exists.
    assert_eq!(level_of(&f, "a").await, 0);

    // The last answer: right. The plan is over, the session finishes.
    let (_, sessions) = diagnostic_turn(
        &f,
        &mut stream,
        9,
        "Una risposta",
        Some((&question, "correct")),
    )
    .await;
    let results = tool_json(&f);
    let end = results.last().unwrap();
    assert_eq!(end["done"], true, "{end}");
    assert_eq!(
        end["summary"],
        json!({"levels": {"a": 3, "b": 1}, "under_evaluation": []})
    );
    let finished = sessions
        .iter()
        .find(|s| s["status"] == "finished")
        .unwrap_or_else(|| panic!("a finished session event: {sessions:?}"));
    assert_eq!(finished["mode"], "diagnostic");
    assert_eq!(finished["result"]["pending_count"], 0);
    assert_eq!(finished["result"]["passed"], Value::Null);
    assert_eq!(
        finished["result"]["level_changes"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    assert_eq!((level_of(&f, "a").await, level_of(&f, "b").await), (3, 1));
    let branches = SqliteSkillRepository::new(f.h.pool.clone())
        .branches(UserId::OWNER, f.id())
        .await
        .unwrap();
    assert_eq!(branches[0].status, BranchStatus::Learning);
    let evidence: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM skill_evidence WHERE source = 'diagnostic'")
            .fetch_one(&f.h.pool)
            .await
            .unwrap();
    assert_eq!(evidence, 4);
    // The session is closed and the topic moves on: the next step is no
    // longer a diagnostic.
    assert_error(&f.current().await, StatusCode::NOT_FOUND, "not_found");
    let step = f.call(Method::GET, &f.path("/next-step"), None).await;
    assert_ne!(step.body["kind"], "diagnostic", "{}", step.body);
}

// ------------------------------------------- assessments in chat, on the stream

/// The reply of a turn and the `session_updated` events that came with it.
async fn reply_and_sessions(stream: &mut Stream) -> (String, Vec<Value>) {
    let (mut text, mut sessions) = (String::new(), Vec::new());
    loop {
        let (event, data) = stream.next_frame().await;
        match event.as_str() {
            "message_delta" => text.push_str(data["payload"]["text"].as_str().unwrap_or_default()),
            "session_updated" => sessions.push(data["payload"]["session"].clone()),
            "message_completed" => return (text, sessions),
            "message_failed" => panic!("the turn failed: {data}"),
            _ => {}
        }
    }
}

/// The Tutor asks for the next slot and says it: returns what `next_question`
/// gave the model and the sessions announced during the turn.
async fn ask_slot(f: &Fixture, stream: &mut Stream, n: u32) -> (Value, Vec<Value>) {
    f.h.llm.push(vec![Step::Tool {
        id: Box::leak(format!("q{n}").into_boxed_str()),
        name: "next_question",
        input: json!({}),
    }]);
    f.h.llm.push(vec![Step::Delta("Una domanda.")]);
    let sent = f.send("Avanti").await;
    assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.body);
    let (text, sessions) = reply_and_sessions(stream).await;
    assert_eq!(text, "Una domanda.");
    (tool_json(f).last().unwrap().clone(), sessions)
}

#[tokio::test]
async fn a_branch_assessment_streams_its_slots_and_its_end() {
    let f = Fixture::new().await;
    f.learning().await;
    at_target(&f).await;
    let mut stream = Stream::open(&f).await;
    let started = f
        .start(json!({"kind": "branch_assessment", "branch_key": "main", "via": "chat"}))
        .await;
    assert_eq!(started.status, StatusCode::CREATED, "{}", started.body);
    let created = stream.next_session().await;
    assert_eq!(created["payload"]["session"], started.body["session"]);
    assert_eq!(created["payload"]["session"]["status"], "active");

    // First slot: presented, answered, graded.
    let (slot, sessions) = ask_slot(&f, &mut stream, 1).await;
    assert!(sessions.is_empty(), "asking a slot changes no session");
    assert_eq!(slot["kind"], "branch", "{slot}");
    assert_eq!(slot["skill"]["key"], "a");
    assert_eq!(slot["done"], false);
    f.h.set_time(common::harness::T0 + time::Duration::minutes(1));
    f.h.llm.push(vec![Step::Tool {
        id: "g1",
        name: "grade_answer",
        input: json!({"slot_id": slot["slot_id"], "question_text": "Una domanda."}),
    }]);
    f.h.llm.push(grader_says("correct"));
    f.h.llm.push(vec![Step::Delta("Esatto.")]);
    f.send("Risposta").await;
    assert_eq!(streamed_reply(&mut stream).await, "Esatto.");
    assert_eq!(tool_json(&f).last().unwrap()["verdict"], "correct");
    assert_eq!(f.current().await.body["status"], "active");

    // The remaining slots, then the Tutor is told the plan is over: the
    // session finishes and the stream says so.
    let mut n = 1;
    let finished;
    loop {
        n += 1;
        let (next, sessions) = ask_slot(&f, &mut stream, n).await;
        if next["done"] == true {
            finished = sessions.last().cloned();
            break;
        }
        f.h.set_time(common::harness::T0 + time::Duration::minutes(i64::from(n)));
        f.h.llm.push(vec![Step::Tool {
            id: Box::leak(format!("g{n}").into_boxed_str()),
            name: "grade_answer",
            input: json!({"slot_id": next["slot_id"], "question_text": "Una domanda."}),
        }]);
        f.h.llm.push(grader_says("correct"));
        f.h.llm.push(vec![Step::Delta("Esatto.")]);
        f.send("Risposta").await;
        streamed_reply(&mut stream).await;
        assert!(n < 10, "the plan never ends");
    }
    let session = finished.expect("the end of the plan announces the session");
    assert_eq!(session["status"], "finished", "{session}");
    assert_eq!(session["result"]["passed"], true, "{session}");
    assert_eq!(session["result"]["pending_count"], 0);
}

#[tokio::test]
async fn a_final_assessment_streams_the_session_becoming_active_after_its_preparation() {
    let f = Fixture::with_scripts(vec![vec![Step::Delta(
        r#"{"prepared_text": "Fix the loop that edits the list while reading it.", "rubric_points": ["Finds the bug", "Delivers a fix"]}"#,
    )]])
    .await;
    f.learning().await;
    at_target(&f).await;
    f.branch_status(BranchStatus::Passed).await;
    let mut stream = Stream::open(&f).await;
    let started = f
        .start(json!({"kind": "final_assessment", "via": "chat"}))
        .await;
    assert_eq!(started.status, StatusCode::CREATED, "{}", started.body);
    let preparing = stream.next_session().await;
    assert_eq!(preparing["payload"]["session"]["status"], "preparing");

    let runner = std::sync::Arc::new(f.h.state.job_runner(vec![(
        domain::JobKind::AssessmentPreparation,
        f.h.state.assessment_preparation_handler(),
    )]));
    assert!(runner.run_next().await.unwrap());
    let active = stream.next_session().await;
    assert_eq!(
        active["payload"]["session"]["id"],
        started.body["session"]["id"]
    );
    assert_eq!(active["payload"]["session"]["status"], "active");
    assert_eq!(f.current().await.body["status"], "active");
}
