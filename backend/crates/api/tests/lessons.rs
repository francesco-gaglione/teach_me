#![allow(clippy::too_many_lines, clippy::needless_pass_by_value)] // one scenario over the whole flow
//! End-to-end tests of lessons, attempts, completion, glossary and records
//! (`docs/contracts/lessons.md`) over the real router and SQLite, in process,
//! with a scripted model. Nothing here calls a real model.

mod common;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use api::app::{Limits, build_router};
use api::state::{AppOptions, AppState};
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::{ScriptedLlm, Step};
use domain::{Clock, IdGenerator, JobKind};
use http_body_util::BodyExt;
use infrastructure::sqlite::{self, Pool};
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::macros::datetime;
use tower::ServiceExt;
use uuid::Uuid;

const TOKEN: &str = common::TOKEN;
const RESOURCE: u128 = 0x51;
const RESOURCE_2: u128 = 0x52;
const FIXTURE: &str =
    include_str!("../../../../docs/contracts/fixtures/lesson-photo-exposure.json");

struct TestClock(Mutex<OffsetDateTime>);
impl Clock for TestClock {
    fn now(&self) -> OffsetDateTime {
        *self.0.lock().unwrap()
    }
}

struct SeqIds(AtomicU64);
impl IdGenerator for SeqIds {
    fn new_id(&self) -> Uuid {
        Uuid::from_u128(
            0x0193_3b4e_0000_7000_8000_0000_0000_0000
                + u128::from(self.0.fetch_add(1, Ordering::SeqCst)),
        )
    }
}

struct Res {
    status: StatusCode,
    body: Value,
}

struct App {
    router: Router,
    pool: Pool,
    llm: Arc<ScriptedLlm>,
}

fn say(text: &str) -> Vec<Step> {
    vec![Step::Delta(Box::leak(text.to_owned().into_boxed_str()))]
}

impl App {
    async fn new(scripts: Vec<Vec<Step>>) -> Self {
        let pool = sqlite::connect("sqlite::memory:").await.unwrap();
        sqlite::migrate(&pool).await.unwrap();
        let llm = ScriptedLlm::with(scripts);
        let mut options = AppOptions::default();
        options.chat.flush_interval = Duration::ZERO;
        let state = AppState::new(
            Arc::new(TestClock(Mutex::new(
                datetime!(2026-11-09 15:00:00.000 UTC),
            ))),
            Arc::new(SeqIds(AtomicU64::new(0))),
            common::auth(),
            &pool,
            llm.clone(),
            options,
        );
        common::sign_in_owner(&state, &pool).await;
        let runner = state.job_runner(vec![
            (JobKind::LessonGeneration, state.generation_handler()),
            (JobKind::LessonCompletion, state.completion_handler()),
        ]);
        tokio::spawn(Arc::new(runner).run());
        Self {
            router: build_router(state, Limits::default()),
            pool,
            llm,
        }
    }

    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> Res {
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"));
        let body = match body {
            Some(v) => {
                req = req.header(header::CONTENT_TYPE, "application/json");
                Body::from(v.to_string())
            }
            None => Body::empty(),
        };
        let res = self
            .router
            .clone()
            .oneshot(req.body(body).unwrap())
            .await
            .unwrap();
        let (parts, body) = res.into_parts();
        let bytes = body.collect().await.unwrap().to_bytes();
        Res {
            status: parts.status,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        }
    }

    async fn get(&self, path: &str) -> Res {
        self.call(Method::GET, path, None).await
    }

    async fn post(&self, path: &str, body: Value) -> Res {
        self.call(Method::POST, path, Some(body)).await
    }

    async fn topic(&self, folder_name: &str) -> String {
        self.topic_in(folder_name, None).await
    }

    async fn topic_in(&self, folder_name: &str, language: Option<&str>) -> String {
        let f = self
            .post("/api/v1/folders", json!({ "name": folder_name }))
            .await;
        let folder = f.body["id"].as_str().unwrap().to_owned();
        let t = self
            .post(
                &format!("/api/v1/folders/{folder}/topics"),
                json!({ "title": "Fotografia", "language": language }),
            )
            .await;
        assert_eq!(t.status, StatusCode::CREATED, "{}", t.body);
        let topic = t.body["id"].as_str().unwrap().to_owned();
        // Lessons are requested freely in standard mode; the socratic path
        // (a lesson only when it is the next step) has its own tests.
        sqlx::query("UPDATE topics SET tutoring_mode = 'standard' WHERE id = ?")
            .bind(&topic)
            .execute(&self.pool)
            .await
            .unwrap();
        topic
    }

    /// The state a topic has after the mission and the research: `ready`,
    /// with a confirmed mission and two knowledge sources.
    async fn make_ready(&self, topic: &str) {
        let at = "2026-11-09T14:00:00.000Z";
        sqlx::query("UPDATE topics SET state = 'ready' WHERE id = ?")
            .bind(topic)
            .execute(&self.pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO missions (topic_id, version, status, why, success_criteria, \
             mission_constraints, out_of_scope, created_at, confirmed_at) \
             VALUES (?, 1, 'confirmed', 'Fotografare bambini', '[\"Scatto nitido\"]', '[]', '[]', ?, ?)",
        )
        .bind(topic)
        .bind(at)
        .bind(at)
        .execute(&self.pool)
        .await
        .unwrap();
        for (position, id) in [RESOURCE, RESOURCE_2].into_iter().enumerate() {
            sqlx::query(
                "INSERT INTO resources (id, topic_id, position, kind, source_type, title, url, \
                 language, annotation, use_for, created_at) \
                 VALUES (?, ?, ?, 'knowledge', 'documentation', ?, ?, 'en', 'Copre gli stop.', 'capire gli stop', ?)",
            )
            .bind(Uuid::from_u128(id).to_string())
            .bind(topic)
            .bind(i64::try_from(position).unwrap())
            .bind(format!("Fonte {id}"))
            .bind(format!("https://example.org/{id}"))
            .bind(at)
            .execute(&self.pool)
            .await
            .unwrap();
        }
    }

    async fn wait_job(&self, topic: &str, kind: &str, status: &str) -> Value {
        for _ in 0..600 {
            let jobs = self.get(&format!("/api/v1/topics/{topic}/jobs")).await.body;
            if let Some(job) = jobs["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|j| j["kind"] == kind)
                && job["status"] == status
            {
                return job.clone();
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the {kind} job never reached {status}");
    }
}

fn document() -> String {
    let mut doc: Value = serde_json::from_str(FIXTURE).unwrap();
    for (i, id) in [RESOURCE, RESOURCE_2].into_iter().enumerate() {
        doc["sources"][i]["resource_id"] = json!(Uuid::from_u128(id).to_string());
    }
    doc.to_string()
}

fn plan() -> String {
    json!({
        "title": "Gli stop", "objective": "Saper compensare uno stop.", "why_now": "La mission lo chiede.",
        "estimated_minutes": 8, "prerequisites": [],
        "concepts": [{"name": "Stop", "skill_key": null, "key_point": "Uno stop raddoppia la luce.", "example": "Un caso con valori.", "steps": ["primo passaggio", "secondo passaggio"], "pitfall": ""}, {"name": "Compensazione", "skill_key": null, "key_point": "Uno stop si ridà.", "example": "Un caso con valori.", "steps": ["primo passaggio", "secondo passaggio"], "pitfall": ""}, {"name": "Tempo", "skill_key": null, "key_point": "Il tempo dimezza la luce.", "example": "Un caso con valori.", "steps": ["primo passaggio", "secondo passaggio"], "pitfall": ""}, {"name": "Diaframma", "skill_key": null, "key_point": "Il diaframma regola la luce.", "example": "Un caso con valori.", "steps": ["primo passaggio", "secondo passaggio"], "pitfall": ""}],
        "terms": {"introduce": [], "reuse": []},
        "primary_source_id": Uuid::from_u128(RESOURCE).to_string(),
        "other_source_ids": [],
        "exercises": [
            {"type": "quiz_single", "purpose": "Riconoscere", "verifies_objective": false},
            {"type": "open_answer", "purpose": "Spiegare", "verifies_objective": true}
        ],
        "lesson_links": [],
        "document_sections": []
    })
    .to_string()
}

fn attempt(block: &str, answer: Value, outcome: Option<&str>) -> Value {
    let mut a = json!({"block_id": block, "attempt_number": 1, "answer": answer, "answered_at": "2026-11-09T15:08:40.000Z"});
    if let Some(o) = outcome {
        a["outcome"] = json!(o);
    }
    a
}

#[tokio::test]
async fn a_lesson_from_generation_to_the_learning_record() {
    let grade = json!({"verdict": "partial", "feedback": "Hai colto l'idea; manca il prezzo.", "misconception": null, "follow_up": {"number": 1, "question": "E se cambiasse il tempo?"}, "explained": false, "points_met": null}).to_string();
    let recorder = json!({
        "records": [{"kind": "demonstrated", "title": "Compensare uno stop", "body": "Hai scelto la compensazione senza rumore.",
            "evidence": "Hai risposto bene.", "evidence_blocks": ["q1"], "supersedes": [], "skill_key": null}],
        "terms": [{"key": "stop", "term": "stop", "definition": "Unità di luce.", "avoid": [], "evidence_blocks": ["q1"]}],
        "cards": [{"front": "Da f/8 a f/5.6?", "back": "Raddoppia la luce.", "record_index": 0, "term_key": null, "unpassed_block": null}]
    })
    .to_string();
    let app = App::new(vec![
        say(&plan()),
        say(&document()),
        say(&grade),
        say(&recorder),
        say("Certo, ti spiego."),
    ])
    .await;
    let topic = app.topic("F").await;

    // Not ready yet.
    let r = app
        .post(&format!("/api/v1/topics/{topic}/lessons"), json!({}))
        .await;
    assert_eq!(
        (r.status, r.body["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("conflict"))
    );
    assert_eq!(
        app.post("/api/v1/topics/nope/lessons", json!({}))
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    let r = app
        .post(
            &format!("/api/v1/topics/{}/lessons", Uuid::from_u128(9)),
            json!({}),
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    app.make_ready(&topic).await;
    let r = app
        .post(&format!("/api/v1/topics/{topic}/lessons"), json!({}))
        .await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.body);
    assert_eq!(r.body["kind"], "lesson_generation");
    assert_eq!(r.body["lesson_id"], Value::Null);
    let job = app.wait_job(&topic, "lesson_generation", "succeeded").await;
    assert_eq!(job["result"]["lesson_number"], 1);
    let lesson_id = job["result"]["lesson_id"].as_str().unwrap().to_owned();
    // This test grades with follow-ups, a socratic lesson's behaviour; the
    // helper made the topic standard so the lesson could be requested.
    sqlx::query("UPDATE lessons SET tutoring_mode = 'socratic' WHERE id = ?")
        .bind(&lesson_id)
        .execute(&app.pool)
        .await
        .unwrap();

    let list = app.get(&format!("/api/v1/topics/{topic}/lessons")).await;
    assert_eq!(list.body["items"].as_array().unwrap().len(), 1);
    assert_eq!(list.body["items"][0]["status"], "not_started");
    assert_eq!(list.body["items"][0]["mission_version"], 1);

    let view = app.get(&format!("/api/v1/lessons/{lesson_id}")).await;
    assert_eq!(view.status, StatusCode::OK);
    assert!(
        !view.body["document"].to_string().contains("rubric"),
        "the rubric never leaves the backend"
    );
    assert!(view.body["document"]["blocks"].as_array().unwrap().len() > 3);
    assert_eq!(view.body["attempts"], json!([]));
    assert_eq!(view.body["language"], "it", "default topic language");
    assert!(view.body["quality_warnings"].is_array());
    assert!(view.body["lesson"]["quality_warnings"].is_array());
    assert!(list.body["items"][0]["quality_warnings"].is_array());
    // A generated lesson is a plain one (lessons.md §2).
    for lesson in [&view.body["lesson"], &list.body["items"][0]] {
        assert_eq!(lesson["kind"], "lesson");
        assert!(["socratic", "standard"].contains(&lesson["tutoring_mode"].as_str().unwrap()));
        assert_eq!(lesson["branch_key"], Value::Null);
        assert_eq!(lesson["skill_keys"], json!([]));
        assert_eq!(lesson["assessment_result"], Value::Null);
    }
    assert_eq!(view.body["completion"], Value::Null);
    assert_eq!(
        app.get("/api/v1/lessons/nope").await.status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        app.get(&format!("/api/v1/lessons/{}", Uuid::from_u128(9)))
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // Attempts: a closed one, a flashcard, and a graded open answer.
    let path = format!("/api/v1/lessons/{lesson_id}/attempts");
    let r = app
        .post(
            &path,
            json!({"attempts": [
                attempt("q1", json!({"option": "c"}), Some("correct")),
                attempt("fc1", json!({"rating": "good"}), None),
            ]}),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["attempts"][0]["block_type"], "quiz_single");
    assert_eq!(r.body["attempts"][1]["outcome"], "correct");
    assert_eq!(r.body["attempts"][1]["grade"], Value::Null);
    let first_id = r.body["attempts"][0]["id"].clone();

    let r = app
        .post(
            &path,
            json!({"attempts": [
                attempt("q1", json!({"option": "a"}), Some("incorrect")),
                attempt("oa1", json!({"text": "Accorcio il tempo e apro il diaframma"}), None),
            ]}),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["attempts"][0]["id"], first_id, "the first one wins");
    assert_eq!(r.body["attempts"][0]["outcome"], "correct");
    assert_eq!(r.body["attempts"][1]["outcome"], "partial");
    assert_eq!(r.body["attempts"][1]["grade"]["verdict"], "partial");
    assert_eq!(
        r.body["attempts"][1]["grade"]["follow_up"],
        json!({"number": 1, "question": "E se cambiasse il tempo?"})
    );
    assert_eq!(r.body["attempts"][1]["grade"]["explained"], false);

    // Validation errors name the field.
    let bad = app
        .post(
            &path,
            json!({"attempts": [attempt("zzz", json!({"option": "c"}), Some("correct"))]}),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad.body["error"]["code"], "validation_failed");
    assert_eq!(
        bad.body["error"]["details"],
        json!([{"field": "attempts[0].block_id", "issue": "not_found"}])
    );
    assert_eq!(
        app.post(&path, json!({"attempts": []})).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let missing = app
        .post(
            &format!("/api/v1/lessons/{}/attempts", Uuid::from_u128(9)),
            json!({"attempts": []}),
        )
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);

    let view = app.get(&format!("/api/v1/lessons/{lesson_id}")).await;
    assert_eq!(view.body["lesson"]["status"], "in_progress");
    assert_eq!(view.body["attempts"].as_array().unwrap().len(), 3);

    // Close it.
    let done = app
        .post(&format!("/api/v1/lessons/{lesson_id}/complete"), json!({}))
        .await;
    assert_eq!(done.status, StatusCode::ACCEPTED, "{}", done.body);
    assert_eq!(done.body["kind"], "lesson_completion");
    assert_eq!(done.body["lesson_id"], lesson_id.as_str());
    let job = app.wait_job(&topic, "lesson_completion", "succeeded").await;
    assert_eq!(
        job["result"],
        json!({"lesson_id": lesson_id, "record_count": 1, "term_count": 1, "review_card_count": 1})
    );
    assert_eq!(
        app.post(&format!("/api/v1/lessons/{lesson_id}/complete"), json!({}))
            .await
            .status,
        StatusCode::CONFLICT
    );
    let late = app
        .post(
            &path,
            json!({"attempts": [attempt("fc1", json!({"rating": "easy"}), None)]}),
        )
        .await;
    assert_eq!(late.status, StatusCode::CONFLICT);

    let view = app.get(&format!("/api/v1/lessons/{lesson_id}")).await;
    assert_eq!(view.body["lesson"]["status"], "completed");
    let completion = &view.body["completion"];
    assert_eq!(completion["job"]["status"], "succeeded");
    assert_eq!(completion["records"][0]["number"], 1);
    assert_eq!(completion["records"][0]["kind"], "demonstrated");
    assert_eq!(completion["terms"][0]["key"], "stop");
    assert_eq!(
        completion["terms"][0]["first_lesson_id"],
        lesson_id.as_str()
    );
    assert_eq!(completion["review_card_count"], 1);

    let glossary = app.get(&format!("/api/v1/topics/{topic}/glossary")).await;
    assert_eq!(glossary.body["items"][0]["term"], "stop");
    assert_eq!(glossary.body["items"][0]["lesson_id"], lesson_id.as_str());
    assert_eq!(
        glossary.body["items"][0]["first_lesson_id"],
        lesson_id.as_str()
    );
    let records = app
        .get(&format!("/api/v1/topics/{topic}/learning-records"))
        .await;
    assert_eq!(records.body["items"].as_array().unwrap().len(), 1);
    assert_eq!(records.body["items"][0]["status"], "active");
    assert_eq!(records.body["items"][0]["superseded_by"], Value::Null);
    let all = app
        .get(&format!(
            "/api/v1/topics/{topic}/learning-records?status=all"
        ))
        .await;
    assert_eq!(all.status, StatusCode::OK);
    assert_eq!(
        app.get(&format!(
            "/api/v1/topics/{topic}/learning-records?status=nope"
        ))
        .await
        .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        app.get(&format!("/api/v1/topics/{topic}/glossary?cursor=zz"))
            .await
            .status,
        StatusCode::BAD_REQUEST
    );

    // The chat opened from the lesson tells the Tutor which one.
    let other_topic = app.topic("G").await;
    let r = app
        .post(
            &format!("/api/v1/topics/{other_topic}/messages"),
            json!({"text": "ciao", "lesson_id": lesson_id}),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        r.body["error"]["details"],
        json!([{"field": "lesson_id", "issue": "not_found"}])
    );
    let r = app
        .post(
            &format!("/api/v1/topics/{topic}/messages"),
            json!({"text": "Non capisco", "lesson_id": lesson_id}),
        )
        .await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.body);
    assert!(
        r.body["user_message"].get("lesson_id").is_none(),
        "the field is not part of the message"
    );
    for _ in 0..400 {
        if app.llm.requests.lock().unwrap().len() >= 5 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let requests = app.llm.requests.lock().unwrap();
    assert!(requests[4].system[1].text.contains("Lezione 1:"));
}

async fn put_empty(app: &App, path: &str) -> Res {
    app.call(Method::PUT, path, Some(json!({"highlights": []})))
        .await
}

#[tokio::test]
async fn highlights_are_saved_whole_served_in_order_and_go_with_the_topic() {
    let app = App::new(vec![say(&plan()), say(&document())]).await;
    let topic = app.topic("F").await;
    app.make_ready(&topic).await;
    app.post(&format!("/api/v1/topics/{topic}/lessons"), json!({}))
        .await;
    let job = app.wait_job(&topic, "lesson_generation", "succeeded").await;
    let lesson = job["result"]["lesson_id"].as_str().unwrap().to_owned();
    let path = format!("/api/v1/lessons/{lesson}/highlights");

    // UTF-16 length of the text of the first paragraph (`intro`) of the fixture.
    let doc: Value = serde_json::from_str(&document()).unwrap();
    let text_of = |id: &str| {
        doc["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["id"] == id)
            .unwrap()["text"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let intro = u32::try_from(text_of("intro").encode_utf16().count()).unwrap();
    let hl = |block: &str, start: u32, end: u32, color: &str| json!({"block_id": block, "start": start, "end": end, "color": color});

    // Out of order and touching; the answer is in document order.
    let r = app
        .call(
            Method::PUT,
            &path,
            Some(json!({"highlights": [
                hl("s1_p1", 0, 5, "pink"),
                hl("intro", 3, intro, "green"),
                hl("intro", 0, 3, "yellow"),
            ]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let expected = json!([
        hl("intro", 0, 3, "yellow"),
        hl("intro", 3, intro, "green"),
        hl("s1_p1", 0, 5, "pink"),
    ]);
    assert_eq!(r.body["highlights"], expected);
    let view = app.get(&format!("/api/v1/lessons/{lesson}")).await;
    assert_eq!(view.body["highlights"], expected);

    // The same body again changes nothing.
    let body = json!({"highlights": [hl("intro", 0, 3, "yellow")]});
    let a = app.call(Method::PUT, &path, Some(body.clone())).await;
    let b = app.call(Method::PUT, &path, Some(body)).await;
    assert_eq!(
        (a.body.clone(), b.body),
        (a.body, json!({"highlights": [hl("intro", 0, 3, "yellow")]}))
    );

    // One past the end, in UTF-16 units: rejected, and the stored set stays.
    let r = app
        .call(
            Method::PUT,
            &path,
            Some(json!({"highlights": [hl("intro", 0, intro + 1, "yellow")]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        r.body["error"]["details"],
        json!([{"field": "highlights[0].end", "issue": "out_of_range"}])
    );
    let r = app
        .call(
            Method::PUT,
            &path,
            Some(json!({"highlights": [hl("q1", 0, 1, "yellow")]})),
        )
        .await;
    assert_eq!(
        r.body["error"]["details"],
        json!([{"field": "highlights[0].block_id", "issue": "invalid"}])
    );
    assert_eq!(
        app.get(&format!("/api/v1/lessons/{lesson}")).await.body["highlights"],
        json!([hl("intro", 0, 3, "yellow")])
    );

    // A completed lesson takes highlights and stays completed.
    sqlx::query("UPDATE lessons SET status = 'completed', completed_at = ? WHERE id = ?")
        .bind("2026-11-09T15:30:00.000Z")
        .bind(&lesson)
        .execute(&app.pool)
        .await
        .unwrap();
    let r = app
        .call(
            Method::PUT,
            &path,
            Some(json!({"highlights": [hl("intro", 1, 2, "blue")]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let view = app.get(&format!("/api/v1/lessons/{lesson}")).await;
    assert_eq!(view.body["lesson"]["status"], "completed");
    assert_eq!(view.body["highlights"], json!([hl("intro", 1, 2, "blue")]));

    // Ids and missing lessons.
    assert_eq!(
        put_empty(&app, "/api/v1/lessons/nope/highlights")
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        put_empty(
            &app,
            &format!("/api/v1/lessons/{}/highlights", Uuid::from_u128(9))
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );

    // An empty set clears; deleting the topic takes the rest away.
    let r = put_empty(&app, &path).await;
    assert_eq!(r.body, json!({"highlights": []}));
    app.call(
        Method::PUT,
        &path,
        Some(json!({"highlights": [hl("intro", 0, 1, "pink")]})),
    )
    .await;
    let gone = app
        .call(Method::DELETE, &format!("/api/v1/topics/{topic}"), None)
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM highlights")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(n, 0);
}

#[tokio::test]
async fn highlights_reject_bad_requests_with_the_exact_errors() {
    let app = App::new(vec![say(&plan()), say(&document())]).await;
    let topic = app.topic("F").await;
    app.make_ready(&topic).await;
    app.post(&format!("/api/v1/topics/{topic}/lessons"), json!({}))
        .await;
    let job = app.wait_job(&topic, "lesson_generation", "succeeded").await;
    let lesson = job["result"]["lesson_id"].as_str().unwrap().to_owned();
    let path = format!("/api/v1/lessons/{lesson}/highlights");
    let hl = |block: &str, start: u32, end: u32| json!({"block_id": block, "start": start, "end": end, "color": "yellow"});
    let details = |r: &Res| r.body["error"]["details"].clone();

    // No array.
    let r = app.call(Method::PUT, &path, Some(json!({}))).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        details(&r),
        json!([{"field": "highlights", "issue": "invalid"}])
    );

    // 501 entries.
    let many: Vec<Value> = (0..501).map(|_| hl("intro", 0, 1)).collect();
    let r = app
        .call(Method::PUT, &path, Some(json!({"highlights": many})))
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        details(&r),
        json!([{"field": "highlights", "issue": "too_many"}])
    );

    // Overlap, reported on the second.
    let r = app
        .call(
            Method::PUT,
            &path,
            Some(json!({"highlights": [hl("intro", 0, 5), hl("intro", 4, 8)]})),
        )
        .await;
    assert_eq!(
        details(&r),
        json!([{"field": "highlights[1].start", "issue": "overlap"}])
    );

    // A paragraph inside a `fallback`, through the stored document.
    let r = app
        .call(
            Method::PUT,
            &path,
            Some(json!({"highlights": [hl("mc_sim_p", 0, 4)]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["highlights"], json!([hl("mc_sim_p", 0, 4)]));
    // Its sibling `code` block is not highlightable.
    let r = app
        .call(
            Method::PUT,
            &path,
            Some(json!({"highlights": [hl("mc_sim_code", 0, 1)]})),
        )
        .await;
    assert_eq!(
        details(&r),
        json!([{"field": "highlights[0].block_id", "issue": "invalid"}])
    );

    // Malformed JSON.
    let req = Request::builder()
        .method(Method::PUT)
        .uri(&path)
        .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{\"highlights\": ["))
        .unwrap();
    let res = app.router.clone().oneshot(req).await.unwrap();
    assert!(
        res.status().is_client_error() && res.status() != StatusCode::NOT_FOUND,
        "{}",
        res.status()
    );

    // None of the failures touched what was stored.
    assert_eq!(
        app.get(&format!("/api/v1/lessons/{lesson}")).await.body["highlights"],
        json!([hl("mc_sim_p", 0, 4)])
    );
}

// ------------------------------------------------------------- strokes

const STROKE_A: &str = "5d7e2b1c-9a40-4f0e-8b63-1c2a7d9e4f10";
const STROKE_B: &str = "5d7e2b1c-9a40-4f0e-8b63-1c2a7d9e4f11";
const STROKE_C: &str = "5d7e2b1c-9a40-4f0e-8b63-1c2a7d9e4f12";

fn stroke(id: &str, block: &str, points: &[i64]) -> Value {
    json!({"id": id, "block_id": block, "color": "ink", "width": "medium", "points": points})
}

impl App {
    async fn lesson(&self) -> (String, String) {
        self.lesson_in(None).await
    }

    async fn lesson_in(&self, language: Option<&str>) -> (String, String) {
        let topic = self.topic_in("F", language).await;
        self.make_ready(&topic).await;
        self.post(&format!("/api/v1/topics/{topic}/lessons"), json!({}))
            .await;
        let job = self
            .wait_job(&topic, "lesson_generation", "succeeded")
            .await;
        (
            topic,
            job["result"]["lesson_id"].as_str().unwrap().to_owned(),
        )
    }

    /// A PUT whose body is the given bytes, as a client that sends them as is.
    async fn put_raw(&self, path: &str, body: Vec<u8>) -> Res {
        let req = Request::builder()
            .method(Method::PUT)
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .unwrap();
        let res = self.router.clone().oneshot(req).await.unwrap();
        let (parts, body) = res.into_parts();
        let bytes = body.collect().await.unwrap().to_bytes();
        Res {
            status: parts.status,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        }
    }
}

#[tokio::test]
async fn strokes_are_saved_whole_served_in_drawing_order_and_go_with_the_topic() {
    let app = App::new(vec![say(&plan()), say(&document())]).await;
    let (topic, lesson) = app.lesson().await;
    let path = format!("/api/v1/lessons/{lesson}/strokes");
    let view_path = format!("/api/v1/lessons/{lesson}");
    assert_eq!(app.get(&view_path).await.body["strokes"], json!([]));

    // The order sent is the order kept, not the order of the document; a
    // block with a `fallback` is one block (`mc_sim`), its children are not.
    let set = json!([
        stroke(STROKE_B, "s1_p1", &[1204, 380, 1311, 402, 1498, 415]),
        stroke(STROKE_A, "intro", &[-40000, 200_000]),
        stroke(STROKE_C, "mc_sim", &[50000, -40000]),
    ]);
    let r = app
        .call(Method::PUT, &path, Some(json!({"strokes": set})))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body, json!({"strokes": set}));
    assert_eq!(app.get(&view_path).await.body["strokes"], set);

    // Resending the same body changes nothing.
    let again = app
        .call(Method::PUT, &path, Some(json!({"strokes": set})))
        .await;
    assert_eq!(again.body, json!({"strokes": set}));
    assert_eq!(app.get(&view_path).await.body["strokes"], set);

    // A rejected request leaves the stored set alone.
    let bad =
        json!({"strokes": [stroke(STROKE_A, "intro", &[1, 2]), stroke(STROKE_B, "zz", &[1, 2])]});
    let r = app.call(Method::PUT, &path, Some(bad)).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(app.get(&view_path).await.body["strokes"], set);

    // Allowed on a completed lesson, which stays completed.
    sqlx::query("UPDATE lessons SET status = 'completed', completed_at = ? WHERE id = ?")
        .bind("2026-11-09T15:30:00.000Z")
        .bind(&lesson)
        .execute(&app.pool)
        .await
        .unwrap();
    let one = json!([stroke(STROKE_A, "intro", &[7, 8])]);
    let r = app
        .call(Method::PUT, &path, Some(json!({"strokes": one})))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let view = app.get(&view_path).await;
    assert_eq!(view.body["lesson"]["status"], "completed");
    assert_eq!(view.body["strokes"], one);

    // Ids and missing lessons.
    let app_ref = &app;
    let empty = |p: String| async move {
        app_ref
            .call(Method::PUT, &p, Some(json!({"strokes": []})))
            .await
            .status
    };
    assert_eq!(
        empty("/api/v1/lessons/nope/strokes".into()).await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        empty(format!("/api/v1/lessons/{}/strokes", Uuid::from_u128(9))).await,
        StatusCode::NOT_FOUND
    );

    // An empty set clears; deleting the topic takes the rest away.
    let r = app
        .call(Method::PUT, &path, Some(json!({"strokes": []})))
        .await;
    assert_eq!(r.body, json!({"strokes": []}));
    app.call(Method::PUT, &path, Some(json!({"strokes": one})))
        .await;
    let gone = app
        .call(Method::DELETE, &format!("/api/v1/topics/{topic}"), None)
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM strokes")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(n, 0);
}

#[tokio::test]
async fn strokes_reject_bad_requests_with_the_exact_errors() {
    let app = App::new(vec![say(&plan()), say(&document())]).await;
    let (_, lesson) = app.lesson().await;
    let path = format!("/api/v1/lessons/{lesson}/strokes");
    let details = |r: &Res| r.body["error"]["details"].clone();
    let ok = || stroke(STROKE_A, "intro", &[1, 2]);
    let with = |key: &str, value: Value| {
        let mut s = ok();
        s[key] = value;
        s
    };
    let without = |key: &str| {
        let mut s = ok();
        s.as_object_mut().unwrap().remove(key);
        s
    };
    let cases: Vec<(Value, &str, &str)> = vec![
        (json!({}), "strokes", "invalid"),
        (json!({"strokes": {}}), "strokes", "invalid"),
        (
            json!({"strokes": [without("id")]}),
            "strokes[0].id",
            "invalid",
        ),
        (
            json!({"strokes": [with("id", json!("x"))]}),
            "strokes[0].id",
            "invalid",
        ),
        (
            json!({"strokes": [with("id", json!(STROKE_A.replace('-', "")))]}),
            "strokes[0].id",
            "invalid",
        ),
        (
            json!({"strokes": [ok(), ok()]}),
            "strokes[1].id",
            "duplicate",
        ),
        (
            json!({"strokes": [without("block_id")]}),
            "strokes[0].block_id",
            "invalid",
        ),
        (
            json!({"strokes": [with("block_id", json!("zz"))]}),
            "strokes[0].block_id",
            "invalid",
        ),
        // Nested in a `fallback`: not a top-level block.
        (
            json!({"strokes": [with("block_id", json!("mc_sim_p"))]}),
            "strokes[0].block_id",
            "invalid",
        ),
        (
            json!({"strokes": [without("color")]}),
            "strokes[0].color",
            "invalid",
        ),
        (
            json!({"strokes": [with("color", json!("pink"))]}),
            "strokes[0].color",
            "invalid",
        ),
        (
            json!({"strokes": [without("width")]}),
            "strokes[0].width",
            "invalid",
        ),
        (
            json!({"strokes": [with("width", json!("huge"))]}),
            "strokes[0].width",
            "invalid",
        ),
        (
            json!({"strokes": [without("points")]}),
            "strokes[0].points",
            "invalid",
        ),
        (
            json!({"strokes": [with("points", json!("1,2"))]}),
            "strokes[0].points",
            "invalid",
        ),
        (
            json!({"strokes": [with("points", json!([1, "2"]))]}),
            "strokes[0].points",
            "invalid",
        ),
        (
            json!({"strokes": [with("points", json!([1.5, 2]))]}),
            "strokes[0].points",
            "invalid",
        ),
        (
            json!({"strokes": [with("points", json!([]))]}),
            "strokes[0].points",
            "invalid",
        ),
        (
            json!({"strokes": [with("points", json!([1, 2, 3]))]}),
            "strokes[0].points",
            "invalid",
        ),
        (
            json!({"strokes": [with("points", json!([-40001, 0]))]}),
            "strokes[0].points",
            "out_of_range",
        ),
        (
            json!({"strokes": [with("points", json!([50001, 0]))]}),
            "strokes[0].points",
            "out_of_range",
        ),
        (
            json!({"strokes": [with("points", json!([0, 200_001]))]}),
            "strokes[0].points",
            "out_of_range",
        ),
        (
            json!({"strokes": [with("points", json!([0, 1e30]))]}),
            "strokes[0].points",
            "out_of_range",
        ),
        (
            json!({"strokes": [with("points", json!(vec![0; 2002]))]}),
            "strokes[0].points",
            "too_many",
        ),
    ];
    for (body, field, issue) in cases {
        let r = app.call(Method::PUT, &path, Some(body.clone())).await;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(
            details(&r),
            json!([{"field": field, "issue": issue}]),
            "{body}"
        );
    }

    // 2001 strokes.
    let many: Vec<Value> = (0..2001)
        .map(|i| {
            stroke(
                &format!("00000000-0000-4000-8000-{i:012}"),
                "intro",
                &[0, 0],
            )
        })
        .collect();
    let r = app
        .call(Method::PUT, &path, Some(json!({"strokes": many})))
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        details(&r),
        json!([{"field": "strokes", "issue": "too_many"}])
    );

    // 201 strokes of 1000 points: 201 000 points in all.
    let heavy: Vec<Value> = (0..201)
        .map(|i| {
            stroke(
                &format!("00000000-0000-4000-8000-{i:012}"),
                "intro",
                &vec![0; 2000],
            )
        })
        .collect();
    let r = app
        .call(Method::PUT, &path, Some(json!({"strokes": heavy})))
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        details(&r),
        json!([{"field": "strokes", "issue": "too_many_points"}])
    );

    // Malformed JSON is a client error and nothing was stored.
    let r = app.put_raw(&path, b"{\"strokes\": [".to_vec()).await;
    assert!(r.status.is_client_error() && r.status != StatusCode::NOT_FOUND);
    assert_eq!(
        app.get(&format!("/api/v1/lessons/{lesson}")).await.body["strokes"],
        json!([])
    );
}

#[tokio::test]
async fn the_strokes_body_limit_is_4_mib_and_only_there() {
    const LIMIT: usize = 4 * 1024 * 1024;
    let app = App::new(vec![say(&plan()), say(&document())]).await;
    let (_, lesson) = app.lesson().await;
    let path = format!("/api/v1/lessons/{lesson}/strokes");

    // Valid JSON padded with spaces to an exact size.
    let padded = |size: usize| {
        let set: Vec<Value> = (0..200)
            .map(|i| {
                // Wide values so the real content is already around 2.8 MB.
                let points: Vec<i64> = (0..2000)
                    .map(|j| if j % 2 == 0 { -39999 } else { 199_999 })
                    .collect();
                stroke(
                    &format!("00000000-0000-4000-8000-{i:012}"),
                    "intro",
                    &points,
                )
            })
            .collect();
        let mut body = json!({"strokes": set}).to_string().into_bytes();
        assert!(body.len() < size);
        body.resize(size, b' ');
        body
    };

    let r = app.put_raw(&path, padded(LIMIT)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["strokes"].as_array().unwrap().len(), 200);
    let view = app.get(&format!("/api/v1/lessons/{lesson}")).await;
    assert_eq!(view.body["strokes"].as_array().unwrap().len(), 200);

    let r = app.put_raw(&path, padded(LIMIT + 1)).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(r.body["error"]["code"], "payload_too_large");

    // Another route keeps the 1 MiB limit.
    let hl = format!("/api/v1/lessons/{lesson}/highlights");
    let mut big = json!({"highlights": []}).to_string().into_bytes();
    big.resize(1024 * 1024 + 1, b' ');
    let r = app.put_raw(&hl, big).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn the_lesson_view_carries_the_language_of_its_topic() {
    let app = App::new(vec![say(&plan()), say(&document())]).await;
    let (_, lesson) = app.lesson_in(Some("en")).await;
    let view = app.get(&format!("/api/v1/lessons/{lesson}")).await;
    assert_eq!(view.status, StatusCode::OK);
    assert_eq!(view.body["language"], "en");
}

fn socratic_grade(verdict: &str, follow_up: Option<(u8, &str)>, explained: bool) -> Vec<Step> {
    say(&json!({"verdict": verdict, "feedback": "Manca ancora il perché.", "misconception": null,
        "follow_up": follow_up.map(|(number, question)| json!({"number": number, "question": question})),
        "explained": explained, "points_met": null})
    .to_string())
}

fn open_attempt(number: u8, text: &str) -> Value {
    json!({"attempts": [{"block_id": "oa1", "attempt_number": number, "answer": {"text": text},
        "answered_at": "2026-11-09T15:08:40.000Z"}]})
}

/// A generated lesson of a topic in `mode`; the scripts after the plan and the
/// document are the Grader's answers, in order.
async fn lesson_in_mode(mode: &str, grades: Vec<Vec<Step>>) -> (App, String) {
    let mut scripts = vec![say(&plan()), say(&document())];
    scripts.extend(grades);
    let app = App::new(scripts).await;
    let topic = app.topic("F").await;
    app.make_ready(&topic).await;
    let r = app
        .post(&format!("/api/v1/topics/{topic}/lessons"), json!({}))
        .await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.body);
    let job = app.wait_job(&topic, "lesson_generation", "succeeded").await;
    let lesson = job["result"]["lesson_id"].as_str().unwrap().to_owned();
    // A socratic lesson is only generated on the lesson step, which needs a
    // whole skill map: the lesson is generated in standard mode and the mode
    // is set afterwards, on the lesson (it snapshots it) and on the topic.
    sqlx::query("UPDATE lessons SET tutoring_mode = ? WHERE id = ?")
        .bind(mode)
        .bind(&lesson)
        .execute(&app.pool)
        .await
        .unwrap();
    let r = app
        .call(
            Method::PATCH,
            &format!("/api/v1/topics/{topic}"),
            Some(json!({"tutoring_mode": mode})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    (app, lesson)
}

#[tokio::test]
async fn a_socratic_open_answer_takes_four_attempts_with_follow_ups() {
    let (app, lesson) = lesson_in_mode(
        "socratic",
        vec![
            socratic_grade("incorrect", Some((1, "Cosa succede al tempo?")), false),
            socratic_grade("incorrect", Some((1, "Cosa succede al tempo?")), false),
            socratic_grade("partial", Some((2, "E al diaframma?")), false),
            socratic_grade("incorrect", Some((3, "Quanti stop sono?")), false),
            socratic_grade("incorrect", None, true),
        ],
    )
    .await;
    let path = format!("/api/v1/lessons/{lesson}/attempts");
    let error_of = |r: &Res| {
        (
            r.status,
            r.body["error"]["code"].as_str().map(str::to_owned),
            r.body["error"]["details"].clone(),
        )
    };

    let r = app.post(&path, open_attempt(1, "boh")).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["attempts"][0]["grade"]["follow_up"]["number"], 1);

    // Attempt 3 without attempt 2.
    let r = app.post(&path, open_attempt(3, "x")).await;
    assert_eq!(
        error_of(&r),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("validation_failed".into()),
            json!([{"field": "attempts[0].attempt_number", "issue": "out_of_order"}])
        )
    );

    // Attempt 1 still pending: attempt 2 is a 409, re-sending attempt 1 grades it.
    sqlx::query(
        "UPDATE attempts SET outcome = 'pending', grade_verdict = NULL, grade_feedback = NULL, \
         grade_follow_up_number = NULL, grade_follow_up_question = NULL WHERE attempt_number = 1",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    let r = app.post(&path, open_attempt(2, "x")).await;
    assert_eq!(
        (r.status, r.body["error"]["code"].as_str()),
        (StatusCode::CONFLICT, Some("attempt_pending"))
    );
    let r = app.post(&path, open_attempt(1, "boh")).await;
    assert_eq!(r.body["attempts"][0]["outcome"], "incorrect", "{}", r.body);

    let r = app.post(&path, open_attempt(2, "il tempo")).await;
    assert_eq!(r.body["attempts"][0]["outcome"], "partial", "{}", r.body);
    assert_eq!(r.body["attempts"][0]["grade"]["follow_up"]["number"], 2);
    let r = app.post(&path, open_attempt(3, "e il diaframma")).await;
    assert_eq!(r.body["attempts"][0]["grade"]["follow_up"]["number"], 3);
    let r = app.post(&path, open_attempt(4, "non so")).await;
    assert_eq!(r.body["attempts"][0]["grade"]["explained"], true);
    assert_eq!(r.body["attempts"][0]["grade"]["follow_up"], Value::Null);

    let r = app.post(&path, open_attempt(5, "ancora")).await;
    assert_eq!(
        error_of(&r),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("validation_failed".into()),
            json!([{"field": "attempts[0].attempt_number", "issue": "attempt_limit"}])
        )
    );

    // The Grader saw the mode and the earlier attempts: the last call's
    // context lists the three before it, with the follow-ups.
    {
        let calls = app.llm.requests.lock().unwrap();
        let last = &calls.last().unwrap().system[1].text;
        assert!(last.contains("socratic_practice"), "{last}");
        assert!(
            last.contains("il tempo") && last.contains("E al diaframma?"),
            "{last}"
        );
    }

    // Restored with the lesson.
    let view = app.get(&format!("/api/v1/lessons/{lesson}")).await;
    let attempts = view.body["attempts"].as_array().unwrap();
    assert_eq!(attempts.len(), 4);
    assert_eq!(
        attempts[1]["grade"]["follow_up"]["question"],
        "E al diaframma?"
    );
    assert_eq!(attempts[3]["grade"]["explained"], true);
}

#[tokio::test]
async fn a_standard_open_answer_keeps_one_attempt() {
    let (app, lesson) = lesson_in_mode(
        "standard",
        vec![socratic_grade("incorrect", Some((1, "ignorato")), false)],
    )
    .await;
    let path = format!("/api/v1/lessons/{lesson}/attempts");
    let r = app.post(&path, open_attempt(1, "boh")).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["attempts"][0]["outcome"], "incorrect");
    assert_eq!(
        r.body["attempts"][0]["grade"]["follow_up"],
        Value::Null,
        "no follow-up outside socratic practice"
    );
    let r = app.post(&path, open_attempt(2, "boh")).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        r.body["error"]["details"],
        json!([{"field": "attempts[0].attempt_number", "issue": "attempt_limit"}])
    );
}

/// Confirms a four-skill decomposition of the lesson's topic through the API
/// and ties the lesson's `q1` and `oa1` blocks to the skill `stops`.
async fn skill_the_lesson(app: &App, lesson: &str) -> String {
    use domain::{
        SkillDraft, SkillRepository, SkillTree, SkillsStamps, SkillsState, TopicId,
        TopicRepository, TopicTitle, UserId,
    };
    use infrastructure::{SqliteSkillRepository, SqliteTopicRepository};

    let (topic, document): (String, String) =
        sqlx::query_as("SELECT topic_id, document FROM lessons WHERE id = ?")
            .bind(lesson)
            .fetch_one(&app.pool)
            .await
            .unwrap();
    let mut doc: Value = serde_json::from_str(&document).unwrap();
    for block in doc["blocks"].as_array_mut().unwrap() {
        if block["id"] == "q1" || block["id"] == "oa1" {
            block["skill"] = json!("stops");
        }
    }
    sqlx::query("UPDATE lessons SET document = ? WHERE id = ?")
        .bind(doc.to_string())
        .bind(lesson)
        .execute(&app.pool)
        .await
        .unwrap();

    let id = TopicId::new(topic.parse().unwrap());
    let draft = |key: &str| SkillDraft {
        key: key.into(),
        name: format!("Skill {key}"),
        description: "What it is".into(),
    };
    let tree = SkillTree::flat(
        &TopicTitle::parse("Fotografia").unwrap(),
        ["stops", "iso", "aperture", "shutter"].map(draft).to_vec(),
    )
    .unwrap();
    SqliteSkillRepository::new(app.pool.clone())
        .replace_tree(UserId::OWNER, id, tree.branches())
        .await
        .unwrap();
    let at = datetime!(2026-11-08 10:00:00 UTC);
    assert!(
        SqliteTopicRepository::new(app.pool.clone())
            .transition_skills_state(
                UserId::OWNER,
                id,
                SkillsState::None,
                SkillsState::Proposed,
                SkillsStamps {
                    version: Some(1),
                    proposed_at: Some(at),
                    confirmed_at: None,
                },
                at,
            )
            .await
            .unwrap()
    );
    let r = app
        .post(
            &format!("/api/v1/topics/{topic}/skills/confirm"),
            json!({"version": 1}),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    topic
}

/// (skill, source, recall, result, attempt id) of every evidence row.
async fn evidence_rows(app: &App) -> Vec<(String, String, String, String, Option<String>)> {
    sqlx::query_as(
        "SELECT skill_key, source, recall, result, attempt_id FROM skill_evidence ORDER BY created_at, id",
    )
    .fetch_all(&app.pool)
    .await
    .unwrap()
}

// These two fail if `.with_evidence(...)` is dropped from the wiring in
// `state.rs`: the unit tests build the services by hand and would not notice.
#[tokio::test]
async fn a_correct_answer_on_a_skilled_block_writes_one_evidence_row_through_the_app() {
    let (app, lesson) =
        lesson_in_mode("socratic", vec![socratic_grade("correct", None, false)]).await;
    skill_the_lesson(&app, &lesson).await;
    let path = format!("/api/v1/lessons/{lesson}/attempts");

    let r = app.post(&path, open_attempt(1, "il tempo")).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["attempts"][0]["outcome"], "correct");
    let attempt_id = r.body["attempts"][0]["id"].as_str().map(str::to_owned);
    let rows = evidence_rows(&app).await;
    assert_eq!(
        rows,
        vec![(
            "stops".to_owned(),
            "exercise".to_owned(),
            "unprompted".to_owned(),
            "pass".to_owned(),
            attempt_id
        )]
    );

    // The app resends its queue: the attempt is graded, no second row.
    let r = app.post(&path, open_attempt(1, "il tempo")).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(evidence_rows(&app).await.len(), 1);
}

#[tokio::test]
async fn an_attempt_graded_at_completion_writes_its_evidence_through_the_app() {
    let recorder = json!({"records": [], "terms": [], "cards": []}).to_string();
    let (app, lesson) = lesson_in_mode(
        "socratic",
        vec![
            say("not a grade"),
            socratic_grade("correct", None, false),
            say(&recorder),
        ],
    )
    .await;
    let topic = skill_the_lesson(&app, &lesson).await;
    let path = format!("/api/v1/lessons/{lesson}/attempts");

    let r = app.post(&path, open_attempt(1, "il tempo")).await;
    assert_eq!(r.body["attempts"][0]["outcome"], "pending", "{}", r.body);
    assert!(
        evidence_rows(&app).await.is_empty(),
        "pending writes nothing"
    );

    let done = app
        .post(&format!("/api/v1/lessons/{lesson}/complete"), json!({}))
        .await;
    assert_eq!(done.status, StatusCode::ACCEPTED, "{}", done.body);
    app.wait_job(&topic, "lesson_completion", "succeeded").await;
    let rows = evidence_rows(&app).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(
        (
            rows[0].0.as_str(),
            rows[0].1.as_str(),
            rows[0].2.as_str(),
            rows[0].3.as_str()
        ),
        ("stops", "exercise", "unprompted", "pass")
    );
}

#[tokio::test]
async fn the_lesson_exposes_kind_branch_skills_and_assessment_result() {
    let (app, lesson) = lesson_in_mode("socratic", vec![]).await;
    sqlx::query(
        "UPDATE lessons SET kind = 'branch_assessment', branch_key = 'ownership', \
         skill_keys = '[\"moves\",\"borrows\"]', \
         assessment_result = '{\"status\":\"failed\",\"failed_skill_keys\":[\"moves\"],\"integrated_passed\":null}', \
         assessment_ended_at = '2026-11-10T08:30:00.000Z' WHERE id = ?",
    )
    .bind(&lesson)
    .execute(&app.pool)
    .await
    .unwrap();

    let view = app.get(&format!("/api/v1/lessons/{lesson}")).await;
    assert_eq!(view.status, StatusCode::OK, "{}", view.body);
    let l = &view.body["lesson"];
    assert_eq!(l["kind"], "branch_assessment");
    assert_eq!(l["tutoring_mode"], "socratic");
    assert_eq!(l["branch_key"], "ownership");
    assert_eq!(l["skill_keys"], json!(["moves", "borrows"]));
    assert_eq!(
        l["assessment_result"],
        json!({"status": "failed", "failed_skill_keys": ["moves"], "integrated_passed": null})
    );
}

/// The document a diagnostic of the `main` branch is: the lesson fixture with
/// one medium and one hard question per skill instead of its exercises.
fn diagnostic_document(skills: &[&str]) -> String {
    let mut doc: Value = serde_json::from_str(&document()).unwrap();
    let blocks = doc["blocks"].as_array().unwrap().clone();
    let head = blocks.iter().take(1).cloned();
    let tail: Vec<Value> = blocks
        .iter()
        .skip(1)
        .filter(|b| matches!(b["type"].as_str(), Some("primary_source" | "ask_agent")))
        .cloned()
        .collect();
    let questions = skills.iter().flat_map(|skill| {
        ["medium", "hard"].map(|difficulty| {
            json!({
                "id": format!("{skill}_{difficulty}"), "type": "open_answer",
                "question": "Spiega.", "required": true, "purpose": "diagnostic",
                "difficulty": difficulty, "rubric": "Deve citare X.", "skill": skill
            })
        })
    });
    // The Validator refuses sources and terms no block cites.
    let cited = tail
        .iter()
        .find_map(|b| b["source"].as_str().map(str::to_owned));
    doc["glossary"] = json!([]);
    doc["sources"]
        .as_array_mut()
        .unwrap()
        .retain(|s| s["key"].as_str() == cited.as_deref());
    doc["blocks"] = Value::Array(head.chain(questions).chain(tail).collect());
    doc.to_string()
}

#[tokio::test]
async fn a_diagnostic_started_from_the_next_step_runs_is_answered_and_places_the_skills() {
    use domain::{
        SkillDraft, SkillRepository, SkillTree, SkillsStamps, SkillsState, TopicRepository,
    };
    const SKILLS: [&str; 4] = ["stops", "shutter", "aperture", "iso"];
    let mut plan: Value = serde_json::from_str(&plan()).unwrap();
    for (concept, key) in plan["concepts"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .zip(SKILLS)
    {
        concept["skill_key"] = json!(key);
    }
    let grade = json!({"verdict": "correct", "feedback": "Esatto.", "misconception": null,
        "follow_up": null, "explained": false, "points_met": null})
    .to_string();
    let recorder = r#"{"records":[],"terms":[],"cards":[]}"#;
    let mut scripts = vec![say(&plan.to_string()), say(&diagnostic_document(&SKILLS))];
    scripts.extend(std::iter::repeat_n(say(&grade), 8));
    scripts.push(say(recorder));
    let app = App::new(scripts).await;
    let topic = app.topic("F").await;
    app.make_ready(&topic).await;
    sqlx::query("UPDATE topics SET tutoring_mode = 'socratic' WHERE id = ?")
        .bind(&topic)
        .execute(&app.pool)
        .await
        .unwrap();
    // A confirmed map of four skills whose only branch is still undiagnosed.
    let topic_id = domain::TopicId::new(topic.parse().unwrap());
    let title = domain::TopicTitle::parse("Fotografia").unwrap();
    let draft = |k: &str| SkillDraft {
        key: k.into(),
        name: format!("Abilità {k}"),
        description: "Sa fare la cosa.".into(),
    };
    let tree = SkillTree::flat(&title, SKILLS.map(draft).to_vec()).unwrap();
    infrastructure::SqliteSkillRepository::new(app.pool.clone())
        .replace_tree(domain::UserId::OWNER, topic_id, tree.branches())
        .await
        .unwrap();
    let at = datetime!(2026-11-09 14:00:00 UTC);
    assert!(
        infrastructure::SqliteTopicRepository::new(app.pool.clone())
            .transition_skills_state(
                domain::UserId::OWNER,
                topic_id,
                SkillsState::None,
                SkillsState::Confirmed,
                SkillsStamps {
                    version: Some(1),
                    proposed_at: Some(at),
                    confirmed_at: Some(at),
                },
                at,
            )
            .await
            .unwrap()
    );
    let step = app.get(&format!("/api/v1/topics/{topic}/next-step")).await;
    assert_eq!(step.body["kind"], "diagnostic", "{}", step.body);

    let r = app
        .post(
            &format!("/api/v1/topics/{topic}/next-step/start"),
            json!({"kind": "diagnostic", "branch_key": "main", "via": "lesson"}),
        )
        .await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{}", r.body);
    let job = app.wait_job(&topic, "lesson_generation", "succeeded").await;
    let lesson_id = job["result"]["lesson_id"].as_str().unwrap().to_owned();
    let view = app.get(&format!("/api/v1/lessons/{lesson_id}")).await;
    assert_eq!(view.body["lesson"]["kind"], "diagnostic", "{}", view.body);
    assert_eq!(view.body["lesson"]["branch_key"], "main");
    assert_eq!(view.body["lesson"]["skill_keys"], json!(SKILLS));

    let path = format!("/api/v1/lessons/{lesson_id}/attempts");
    for skill in SKILLS {
        for difficulty in ["medium", "hard"] {
            let a = json!({"block_id": format!("{skill}_{difficulty}"), "attempt_number": 1,
                "answer": {"text": "risposta"}, "answered_at": "2026-11-09T15:08:40.000Z"});
            let r = app.post(&path, json!({"attempts": [a]})).await;
            assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        }
    }
    let done = app
        .post(&format!("/api/v1/lessons/{lesson_id}/complete"), json!({}))
        .await;
    assert_eq!(done.status, StatusCode::ACCEPTED, "{}", done.body);
    app.wait_job(&topic, "lesson_completion", "succeeded").await;

    // Every question right: each skill is placed at the top of a diagnostic.
    let map = app.get(&format!("/api/v1/topics/{topic}/skills")).await;
    let levels: Vec<i64> = map.body["branches"][0]["skills"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["level"].as_i64().unwrap())
        .collect();
    assert_eq!(levels, [3, 3, 3, 3], "{}", map.body);
}
