//! The `skill_backfill` job over in-memory fakes and a scripted model: the
//! assignment of records and cards, the records left out, the estimated levels.

use std::sync::Arc;
use std::time::Duration;

use domain::llm::LlmEvent;
use domain::{
    CardOrigin, CardSchedule, CardStatus, JobKind, JobStatus, LearningRecord, LearningRecordId,
    LessonId, Mission, MissionContent, Rating, RecordKind, RecordStatus, ReviewCard, ReviewCardId,
    ReviewLog, ReviewLogId, SkillKey, SkillsState, UserId,
};
use serde_json::{Value, json};
use time::macros::datetime;
use time::{Duration as Span, OffsetDateTime};
use uuid::Uuid;

use crate::chat_tests::{Fixture, SLOW, fixture_with};
use crate::fakes::Step;
use crate::{JobRunner, JobSettings, RunSkillBackfill, SkillDecomposer};

const NOW: OffsetDateTime = datetime!(2026-11-08 10:00:00 UTC);

fn uuid(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn reply(value: &Value) -> Vec<Step> {
    vec![Step::Event(LlmEvent::TextDelta {
        block: 0,
        text: value.to_string(),
    })]
}

/// Six skills `k0`..`k5` and the given `(record number, skill key)` pairs.
fn output(pairs: &[(u32, String)]) -> Value {
    let skills: Vec<Value> = (0..6)
        .map(|i| json!({"key": format!("k{i}"), "name": format!("Predict outcome {i}"), "description": "Answer one question about it."}))
        .collect();
    json!({
        "structure": "flat",
        "skills": skills,
        "branches": [],
        "record_assignments": pairs.iter().map(|(n, k)| json!({"record_id": n, "skill_key": k})).collect::<Vec<_>>(),
    })
}

fn rid(number: u32) -> LearningRecordId {
    LearningRecordId::new(uuid(1000 + u128::from(number)))
}

fn cid(number: u32) -> ReviewCardId {
    ReviewCardId::new(uuid(2000 + u128::from(number)))
}

impl Fixture {
    /// A topic with a confirmed mission and no skills yet, being backfilled.
    fn existing_topic(&self) {
        let mut s = self.repo.0.lock().unwrap();
        let content = MissionContent::parse(
            "Voglio leggere codice axum",
            "Programmo in Kotlin",
            &["Leggo un servizio axum".to_owned()],
            &["30 minuti al giorno".to_owned()],
            &[],
        )
        .unwrap();
        let mut mission = Mission::draft(self.topic, 2, content, NOW);
        mission.confirm(NOW).unwrap();
        s.missions.push(mission);
        s.topics
            .iter_mut()
            .find(|t| t.id == self.topic)
            .unwrap()
            .skills_state = SkillsState::Generating;
    }

    fn add_record(&self, number: u32, status: RecordStatus, card: bool) {
        let mut s = self.repo.0.lock().unwrap();
        s.records.push(LearningRecord {
            id: rid(number),
            topic_id: self.topic,
            number,
            kind: RecordKind::Demonstrated,
            title: format!("Record {number}"),
            body: "Used it correctly".into(),
            evidence: "e".into(),
            status,
            superseded_by: None,
            skill_key: None,
            lesson_id: LessonId::new(uuid(1)),
            created_at: NOW - Span::days(60),
        });
        if card {
            s.cards.push(ReviewCard {
                id: cid(number),
                topic_id: self.topic,
                lesson_id: LessonId::new(uuid(1)),
                origin: CardOrigin::Record(rid(number)),
                front: "q".into(),
                back: "a".into(),
                skill_key: None,
                status: CardStatus::Active,
                suspension: None,
                schedule: CardSchedule::initial(NOW),
                created_at: NOW - Span::days(60),
                to_consolidate: false,
            });
        }
    }

    /// A vote on the card of record `number`, `days_ago` days before now.
    fn vote(&self, number: u32, rating: Rating, days_ago: i64, undone: bool) {
        let at = NOW - Span::days(days_ago);
        let mut s = self.repo.0.lock().unwrap();
        let n = s.review_logs.len() as u128;
        s.review_logs.push(ReviewLog {
            id: ReviewLogId::new(uuid(3000 + n)),
            card_id: cid(number),
            rating,
            reviewed_at: at,
            before: CardSchedule::initial(NOW),
            after: CardSchedule::initial(NOW),
            created_at: at,
            undone_at: undone.then_some(at),
        });
    }

    fn backfill_handler(&self) -> Arc<RunSkillBackfill> {
        Arc::new(RunSkillBackfill::new(
            self.repo.clone(),
            self.repo.clone(),
            self.repo.clone(),
            self.repo.clone(),
            self.repo.clone(),
            self.repo.clone(),
            self.events.clone(),
            SkillDecomposer::new(self.llm.clone(), crate::prompts::skill_prompts()),
            self.clock.clone(),
        ))
    }

    async fn run_backfill(&self) -> domain::Job {
        self.jobs
            .enqueue(UserId::OWNER, self.topic, JobKind::SkillBackfill)
            .await
            .unwrap();
        let runner = JobRunner::new(
            self.jobs.clone(),
            JobSettings {
                max_concurrent: 1,
                job_timeout: Duration::from_secs(30),
                max_attempts: 3,
                store_retry_delay: Duration::from_millis(1),
            },
        )
        .with_handler(JobKind::SkillBackfill, self.backfill_handler());
        assert!(runner.run_next().await.unwrap());
        let s = self.repo.0.lock().unwrap();
        s.jobs
            .iter()
            .find(|j| j.kind == JobKind::SkillBackfill)
            .cloned()
            .unwrap()
    }

    fn record_key(&self, number: u32) -> Option<SkillKey> {
        let s = self.repo.0.lock().unwrap();
        s.records
            .iter()
            .find(|r| r.id == rid(number))
            .unwrap()
            .skill_key
            .clone()
    }

    fn card_key(&self, number: u32) -> Option<SkillKey> {
        let s = self.repo.0.lock().unwrap();
        s.cards
            .iter()
            .find(|c| c.id == cid(number))
            .unwrap()
            .skill_key
            .clone()
    }

    fn skill(&self, key: &str) -> domain::Skill {
        let s = self.repo.0.lock().unwrap();
        s.skill_trees
            .iter()
            .filter(|(t, _)| *t == self.topic)
            .flat_map(|(_, b)| b.iter())
            .flat_map(|b| b.skills.iter())
            .find(|k| k.key.as_str() == key)
            .cloned()
            .unwrap()
    }
}

async fn fixture(replies: &[Value]) -> Fixture {
    let f = fixture_with(replies.iter().map(reply).collect(), SLOW, 4, |llm| llm).await;
    f.existing_topic();
    f
}

fn key(k: &str) -> String {
    k.to_owned()
}

#[tokio::test]
async fn it_assigns_records_and_cards_proposes_the_map_and_estimates_the_levels() {
    // Records 1-2 (k0): both reviewed well, no again -> 3.
    // 3-4 (k1): one reviewed, one with no card -> 2.
    // 5-6 (k2): both reviewed, but one `again` 10 days ago -> 2.
    // 7-8 (k3): both reviewed; an old again (40 days) and an undone recent one
    //           do not count -> 3.
    // k4 and k5 have no record -> 0. Record 9 is superseded and not shown.
    let pairs: Vec<(u32, String)> = [
        (1, "k0"),
        (2, "k0"),
        (3, "k1"),
        (4, "k1"),
        (5, "k2"),
        (6, "k2"),
        (7, "k3"),
        (8, "k3"),
    ]
    .iter()
    .map(|(n, k)| (*n, key(k)))
    .collect();
    let f = fixture(&[output(&pairs)]).await;
    for n in 1..=8 {
        f.add_record(n, RecordStatus::Active, n != 4);
    }
    f.add_record(9, RecordStatus::Superseded, true);
    for n in [1, 2, 3, 5, 6, 7, 8] {
        f.vote(n, Rating::Good, 20, false);
    }
    f.vote(6, Rating::Again, 10, false);
    f.vote(7, Rating::Again, 40, false);
    f.vote(7, Rating::Again, 1, true);

    let job = f.run_backfill().await;

    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    // The map is a new proposed version 1, stamped with the mission read.
    {
        let s = f.repo.0.lock().unwrap();
        let t = s.topics.iter().find(|t| t.id == f.topic).unwrap();
        assert_eq!(t.skills_state, SkillsState::Proposed);
        assert_eq!(t.skills_version, Some(1));
        assert_eq!(s.skill_mission_versions, vec![(f.topic, 2)]);
    }
    // Records and their cards carry the key; the record with no card too.
    for (n, k) in &pairs {
        assert_eq!(
            f.record_key(*n).as_ref().map(SkillKey::as_str),
            Some(k.as_str())
        );
        if *n != 4 {
            assert_eq!(
                f.card_key(*n).as_ref().map(SkillKey::as_str),
                Some(k.as_str())
            );
        }
    }
    assert_eq!(f.record_key(9), None);
    assert_eq!(f.card_key(9), None);
    // Estimates.
    for (k, level) in [
        ("k0", 3),
        ("k1", 2),
        ("k2", 2),
        ("k3", 3),
        ("k4", 0),
        ("k5", 0),
    ] {
        let skill = f.skill(k);
        assert_eq!(skill.level.get(), level, "{k}");
        assert!(skill.estimated, "{k}");
        assert_eq!(skill.peak_level.get(), 0, "{k}");
    }
    // The steps and the events.
    let kinds = f.kinds();
    assert!(
        kinds.iter().any(|k| k.contains("skills_proposed")),
        "{kinds:?}"
    );
}

#[tokio::test]
async fn records_over_the_cap_keep_a_null_skill() {
    // 201 active records: the model sees the 200 highest, number 1 is left out.
    let n = u32::try_from(crate::skill_decomposition::MAX_RECORDS_ASSIGNED).unwrap();
    let pairs: Vec<(u32, String)> = (2..=n + 1).map(|i| (i, key("k0"))).collect();
    let f = fixture(&[output(&pairs)]).await;
    for i in 1..=n + 1 {
        f.add_record(i, RecordStatus::Active, i == 1);
    }

    let job = f.run_backfill().await;

    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_eq!(f.record_key(1), None);
    assert_eq!(f.card_key(1), None);
    assert_eq!(f.record_key(2).as_ref().map(SkillKey::as_str), Some("k0"));
    assert_eq!(
        f.record_key(n + 1).as_ref().map(SkillKey::as_str),
        Some("k0")
    );
    // 200 records with no review at all: level 2.
    assert_eq!(f.skill("k0").level.get(), 2);
}

#[tokio::test]
async fn a_topic_with_no_records_gets_level_zero_estimates() {
    let f = fixture(&[output(&[])]).await;

    let job = f.run_backfill().await;

    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let skill = f.skill("k0");
    assert_eq!(skill.level.get(), 0);
    assert!(skill.estimated);
}

#[tokio::test]
async fn a_topic_that_already_has_skills_is_left_alone() {
    let f = fixture(&[]).await;
    f.repo
        .0
        .lock()
        .unwrap()
        .topics
        .iter_mut()
        .find(|t| t.id == f.topic)
        .unwrap()
        .skills_state = SkillsState::Confirmed;

    let job = f.run_backfill().await;

    assert_eq!(job.status, JobStatus::Succeeded);
    assert!(f.llm.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_topic_that_is_not_generating_fails_without_calling_the_model() {
    let f = fixture(&[]).await;
    f.repo
        .0
        .lock()
        .unwrap()
        .topics
        .iter_mut()
        .find(|t| t.id == f.topic)
        .unwrap()
        .skills_state = SkillsState::None;

    let job = f.run_backfill().await;

    assert_eq!(job.status, JobStatus::Failed);
    assert!(f.llm.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_card_with_no_votes_counts_as_zero_successful_reviews() {
    let pairs = vec![(1, key("k0"))];
    let f = fixture(&[output(&pairs)]).await;
    f.add_record(1, RecordStatus::Active, true);

    let job = f.run_backfill().await;

    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_eq!(f.skill("k0").level.get(), 2);
    assert_eq!(f.card_key(1).as_ref().map(SkillKey::as_str), Some("k0"));
}
