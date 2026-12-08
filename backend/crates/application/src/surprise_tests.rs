//! Surprise checks (`skills.md` §7.6-§7.7) over in-memory fakes.

use std::sync::Arc;

use domain::{
    AttemptId, Evidence, EvidenceId, EvidenceRecord, EvidenceRepository, EvidenceSource,
    EvidenceVerdict, ExerciseClass, FolderId, LessonId, Probe, Recall, SessionKind, SessionRef,
    Skill, SkillDraft, SkillKey, SkillLevel, SkillRepository, SkillTree, SkillsState, TargetLevel,
    Topic, TopicId, TopicMode, TopicTitle, UserId,
};
use time::macros::datetime;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::fakes::{MemRepo, SeqIds, TestClock};
use crate::{SkillEvidence, SurpriseChecks, SurpriseChoice, SurpriseOutcome, SurpriseSession};

const USER: UserId = UserId::OWNER;
const NOW: OffsetDateTime = datetime!(2026-11-30 12:00:00 UTC);

fn lvl(n: u8) -> SkillLevel {
    SkillLevel::new(n).unwrap()
}

fn key(s: &str) -> SkillKey {
    SkillKey::parse(s).unwrap()
}

fn topic_id() -> TopicId {
    TopicId::new(Uuid::from_u128(1))
}

struct Fixture {
    mem: Arc<MemRepo>,
    clock: Arc<TestClock>,
    checks: SurpriseChecks,
}

/// A socratic topic with a confirmed map and the skills `s0`..`s3`, all at level 3.
async fn fixture(target: TargetLevel) -> Fixture {
    let mem = Arc::new(MemRepo::default());
    let title = TopicTitle::parse("Rust").unwrap();
    let mut topic = Topic::new(
        topic_id(),
        USER,
        FolderId::new(Uuid::from_u128(5)),
        title.clone(),
        NOW - Duration::days(30),
    );
    topic.tutoring_mode = TopicMode::Socratic;
    topic.skills_state = SkillsState::Confirmed;
    topic.target_level = target;
    mem.0.lock().unwrap().topics.push(topic);
    let draft = |k: &str| SkillDraft {
        key: k.into(),
        name: k.into(),
        description: "d".into(),
    };
    let tree = SkillTree::flat(
        &title,
        vec![draft("s0"), draft("s1"), draft("s2"), draft("s3")],
    )
    .unwrap();
    mem.replace_tree(USER, topic_id(), tree.branches())
        .await
        .unwrap();
    let clock = Arc::new(TestClock::new(NOW));
    let recorder = Arc::new(SkillEvidence::new(
        mem.clone(),
        mem.clone(),
        clock.clone(),
        Arc::new(SeqIds::default()),
        Arc::new(crate::DiagnosisHistory::new(
            mem.clone(),
            mem.clone(),
            mem.clone(),
        )),
    ));
    let checks = SurpriseChecks::new(mem.clone(), mem.clone(), recorder, clock.clone());
    let f = Fixture { mem, clock, checks };
    f.each_skill(|s| {
        s.level = lvl(3);
        s.peak_level = lvl(3);
    });
    f
}

impl Fixture {
    fn each_skill(&self, change: impl Fn(&mut Skill)) {
        for b in &mut self.mem.0.lock().unwrap().skill_trees[0].1 {
            b.skills.iter_mut().for_each(&change);
        }
    }

    fn set(&self, k: &str, change: impl FnOnce(&mut Skill)) {
        let mut s = self.mem.0.lock().unwrap();
        let skill = s.skill_trees[0]
            .1
            .iter_mut()
            .flat_map(|b| b.skills.iter_mut())
            .find(|x| x.key.as_str() == k)
            .unwrap();
        change(skill);
    }

    fn skill(&self, k: &str) -> Skill {
        self.mem.0.lock().unwrap().skill_trees[0]
            .1
            .iter()
            .flat_map(|b| b.skills.iter())
            .find(|x| x.key.as_str() == k)
            .cloned()
            .unwrap()
    }

    fn topic(&self) -> Topic {
        self.mem.0.lock().unwrap().topics[0].clone()
    }

    fn rows(&self) -> usize {
        self.mem.0.lock().unwrap().evidence.len()
    }

    async fn pick_lesson(&self) -> Option<SurpriseChoice> {
        self.checks
            .pick_for_lesson(USER, &self.topic())
            .await
            .unwrap()
    }

    async fn pick_chat(&self) -> Option<SurpriseChoice> {
        self.checks
            .pick_for_chat(USER, &self.topic())
            .await
            .unwrap()
    }

    /// Stores evidence as if written earlier (history only, the skill is not touched).
    async fn seed(
        &self,
        id: u128,
        skill: &str,
        source: EvidenceSource,
        probe: Probe,
        session: SessionRef,
        at: OffsetDateTime,
    ) {
        let evidence = Evidence::new(
            source,
            EvidenceVerdict::Correct,
            Recall::Unprompted,
            ExerciseClass::Open,
            probe,
            Some(session),
            at,
        )
        .unwrap();
        let record = EvidenceRecord {
            id: EvidenceId::new(Uuid::from_u128(id)),
            topic_id: topic_id(),
            skill_key: key(skill),
            evidence,
            lesson_id: None,
            block_id: None,
            attempt_id: None,
            slot_id: None,
            card_id: None,
            level_before: lvl(3),
            level_after: lvl(3),
            previous_level_changed_at: None,
            previous_last_demoted_at: None,
        };
        self.mem.insert(USER, &record).await.unwrap();
    }

    async fn evidence_of(&self, skill: &str) -> Vec<EvidenceRecord> {
        self.mem
            .list_for_skill(USER, topic_id(), &key(skill))
            .await
            .unwrap()
    }

    async fn record(
        &self,
        skill: &str,
        verdict: EvidenceVerdict,
        session: SurpriseSession,
    ) -> bool {
        self.checks
            .record_outcome(
                USER,
                &self.topic(),
                SurpriseOutcome {
                    skill_key: key(skill),
                    verdict,
                    probe: Probe::Standard,
                    session,
                    answered_at: NOW,
                },
            )
            .await
            .unwrap()
    }
}

fn lesson_session(n: u128) -> SessionRef {
    SessionRef {
        kind: SessionKind::Lesson,
        id: Uuid::from_u128(n),
    }
}

fn chat_session(n: u128) -> SessionRef {
    SessionRef {
        kind: SessionKind::Chat,
        id: Uuid::from_u128(n),
    }
}

fn in_lesson(n: u128, attempt: u128) -> SurpriseSession {
    SurpriseSession::Lesson {
        lesson: LessonId::new(Uuid::from_u128(n)),
        block_id: "sc".into(),
        attempt: AttemptId::new(Uuid::from_u128(attempt)),
    }
}

fn in_chat(session: u128, answer: u128) -> SurpriseSession {
    SurpriseSession::Chat {
        session: Uuid::from_u128(session),
        answer_message: domain::MessageId::new(Uuid::from_u128(answer)),
    }
}

// ---- pick ----

#[tokio::test]
async fn standard_mode_and_an_unconfirmed_map_have_no_surprise_check() {
    let f = fixture(TargetLevel::Four).await;
    assert!(f.pick_lesson().await.is_some());
    f.mem.0.lock().unwrap().topics[0].tutoring_mode = TopicMode::Standard;
    assert_eq!(f.pick_lesson().await, None);
    assert_eq!(f.pick_chat().await, None);
    f.mem.0.lock().unwrap().topics[0].tutoring_mode = TopicMode::Socratic;
    f.mem.0.lock().unwrap().topics[0].skills_state = SkillsState::Proposed;
    assert_eq!(f.pick_lesson().await, None);
}

#[tokio::test]
async fn a_recheck_comes_before_a_higher_level() {
    let f = fixture(TargetLevel::Four).await;
    f.set("s0", |s| s.level = lvl(4));
    f.set("s2", |s| {
        s.level = lvl(1);
        s.recheck_due_at = Some(NOW - Duration::hours(3));
    });
    let choice = f.pick_lesson().await.unwrap();
    assert_eq!(choice.skill_key, key("s2"));
    assert_eq!(choice.probe, Probe::Standard);
}

#[tokio::test]
async fn a_recheck_not_yet_reached_leaves_the_skill_out() {
    let f = fixture(TargetLevel::Four).await;
    f.set("s0", |s| {
        s.level = lvl(5);
        s.recheck_due_at = Some(NOW + Duration::hours(3));
    });
    assert_eq!(f.pick_lesson().await.unwrap().skill_key, key("s1"));
    f.each_skill(|s| s.level = lvl(1));
    f.set("s0", |s| s.level = lvl(5));
    assert_eq!(f.pick_lesson().await, None);
}

#[tokio::test]
async fn without_a_recheck_the_highest_level_checked_longest_ago_wins() {
    let f = fixture(TargetLevel::Four).await;
    f.set("s1", |s| s.level = lvl(4));
    assert_eq!(f.pick_lesson().await.unwrap().skill_key, key("s1"));
    // Checked 47 hours ago: not yet a candidate; the next one is.
    f.set("s1", |s| {
        s.last_checked_at = Some(NOW - Duration::hours(47));
    });
    assert_eq!(f.pick_lesson().await.unwrap().skill_key, key("s0"));
}

#[tokio::test]
async fn no_candidate_means_no_surprise_check() {
    let f = fixture(TargetLevel::Four).await;
    f.each_skill(|s| s.level = lvl(1));
    assert_eq!(f.pick_lesson().await, None);
    f.each_skill(|s| {
        s.level = lvl(3);
        s.last_checked_at = Some(NOW - Duration::hours(1));
    });
    assert_eq!(f.pick_lesson().await, None);
}

#[tokio::test]
async fn a_level_4_skill_with_target_5_asks_for_the_proof_still_missing() {
    let f = fixture(TargetLevel::Five).await;
    f.set("s0", |s| s.level = lvl(4));
    let first = f.pick_lesson().await.unwrap();
    assert_eq!(
        first,
        SurpriseChoice {
            skill_key: key("s0"),
            probe: Probe::EdgeCase
        }
    );
    f.seed(
        10,
        "s0",
        EvidenceSource::Exercise,
        Probe::EdgeCase,
        lesson_session(1),
        NOW - Duration::days(3),
    )
    .await;
    assert_eq!(f.pick_lesson().await.unwrap().probe, Probe::TeachBack);
    // Level 4 with target 4, and level 3 with target 5, are asked the standard way.
    f.mem.0.lock().unwrap().topics[0].target_level = TargetLevel::Four;
    assert_eq!(f.pick_lesson().await.unwrap().probe, Probe::Standard);
}

// ---- chat gap ----

#[tokio::test]
async fn chat_is_offered_only_after_48_hours_since_the_last_chat_check() {
    let f = fixture(TargetLevel::Four).await;
    assert!(f.pick_chat().await.is_some(), "never had one");
    f.seed(
        11,
        "s1",
        EvidenceSource::SurpriseCheck,
        Probe::Standard,
        chat_session(7),
        NOW - Duration::hours(47),
    )
    .await;
    assert_eq!(f.pick_chat().await, None, "47 h ago");
    f.clock.set(NOW + Duration::hours(2));
    assert!(f.pick_chat().await.is_some(), "49 h ago");
}

#[tokio::test]
async fn lesson_surprise_checks_do_not_count_for_the_chat_gap() {
    let f = fixture(TargetLevel::Four).await;
    f.seed(
        12,
        "s1",
        EvidenceSource::SurpriseCheck,
        Probe::Standard,
        lesson_session(7),
        NOW - Duration::hours(1),
    )
    .await;
    assert!(f.pick_chat().await.is_some());
    // And an ordinary chat answer is not a surprise check either.
    f.seed(
        13,
        "s1",
        EvidenceSource::Exercise,
        Probe::Standard,
        chat_session(8),
        NOW - Duration::hours(1),
    )
    .await;
    assert!(f.pick_chat().await.is_some());
}

// ---- outcome ----

/// `s0` at level 3 with one open, unprompted pass two days ago, so the next
/// unprompted pass in another session takes it to level 4.
async fn ready_to_climb(f: &Fixture) {
    f.seed(
        20,
        "s0",
        EvidenceSource::Exercise,
        Probe::Standard,
        lesson_session(1),
        NOW - Duration::days(2),
    )
    .await;
    f.set("s0", |s| s.level_changed_at = Some(NOW - Duration::days(5)));
}

#[tokio::test]
async fn a_passed_check_counts_as_unprompted_recall_and_promotes_to_level_4() {
    let f = fixture(TargetLevel::Four).await;
    ready_to_climb(&f).await;
    assert!(
        f.record("s0", EvidenceVerdict::Correct, in_lesson(2, 100))
            .await
    );
    assert_eq!(f.skill("s0").level, lvl(4));
    let rows = f.evidence_of("s0").await;
    let row = rows.last().unwrap();
    assert_eq!(row.evidence.source, EvidenceSource::SurpriseCheck);
    assert_eq!(row.evidence.recall, Recall::Unprompted);
    assert_eq!(row.evidence.exercise_class, ExerciseClass::Open);
    assert_eq!(row.lesson_id, Some(LessonId::new(Uuid::from_u128(2))));
    assert_eq!(row.block_id.as_deref(), Some("sc"));
    assert_eq!((row.level_before, row.level_after), (lvl(3), lvl(4)));
}

#[tokio::test]
async fn a_pass_that_the_rules_do_not_allow_to_count_stays_at_the_level() {
    // The earlier pass is in the same lesson: not independent.
    let f = fixture(TargetLevel::Four).await;
    ready_to_climb(&f).await;
    f.mem.0.lock().unwrap().evidence.clear();
    f.seed(
        21,
        "s0",
        EvidenceSource::Exercise,
        Probe::Standard,
        lesson_session(2),
        NOW - Duration::days(2),
    )
    .await;
    assert!(
        f.record("s0", EvidenceVerdict::Correct, in_lesson(2, 100))
            .await
    );
    assert_eq!(f.skill("s0").level, lvl(3));
}

#[tokio::test]
async fn a_failed_check_demotes_and_partial_counts_as_failed() {
    for verdict in [EvidenceVerdict::Incorrect, EvidenceVerdict::Partial] {
        let f = fixture(TargetLevel::Four).await;
        assert!(f.record("s1", verdict, in_chat(3, 100)).await);
        let skill = f.skill("s1");
        assert_eq!(skill.level, lvl(2), "{verdict:?}");
        assert_eq!(skill.last_demoted_at, Some(NOW));
        let rows = f.evidence_of("s1").await;
        assert_eq!(rows[0].evidence.result, domain::EvidenceResult::Fail);
        assert_eq!(rows[0].evidence.session, Some(chat_session(3)));
    }
}

#[tokio::test]
async fn a_second_fail_within_a_day_keeps_the_level_but_is_recorded() {
    let f = fixture(TargetLevel::Four).await;
    assert!(
        f.record("s1", EvidenceVerdict::Incorrect, in_chat(3, 100))
            .await
    );
    assert!(
        f.record("s1", EvidenceVerdict::Incorrect, in_chat(3, 101))
            .await
    );
    assert_eq!(f.skill("s1").level, lvl(2));
    assert_eq!(f.evidence_of("s1").await.len(), 2);
}

#[tokio::test]
async fn the_first_check_clears_the_recheck_passed_or_not() {
    for verdict in [EvidenceVerdict::Correct, EvidenceVerdict::Incorrect] {
        let f = fixture(TargetLevel::Four).await;
        f.set("s2", |s| s.recheck_due_at = Some(NOW - Duration::hours(2)));
        f.set("s3", |s| s.recheck_due_at = Some(NOW + Duration::hours(2)));
        assert!(f.record("s2", verdict, in_lesson(2, 100)).await);
        assert_eq!(f.skill("s2").recheck_due_at, None, "{verdict:?}");
        assert!(
            f.skill("s3").recheck_due_at.is_some(),
            "other skills keep theirs"
        );
    }
}

#[tokio::test]
async fn a_chat_answer_clears_the_recheck() {
    let f = fixture(TargetLevel::Four).await;
    f.set("s2", |s| s.recheck_due_at = Some(NOW - Duration::hours(2)));
    assert!(
        f.record("s2", EvidenceVerdict::Incorrect, in_chat(3, 100))
            .await
    );
    assert_eq!(f.skill("s2").recheck_due_at, None);
}

#[tokio::test]
async fn nothing_is_recorded_in_standard_mode_or_before_the_map_is_confirmed() {
    let f = fixture(TargetLevel::Four).await;
    f.mem.0.lock().unwrap().topics[0].tutoring_mode = TopicMode::Standard;
    assert!(
        !f.record("s1", EvidenceVerdict::Incorrect, in_lesson(2, 100))
            .await
    );
    f.mem.0.lock().unwrap().topics[0].tutoring_mode = TopicMode::Socratic;
    f.mem.0.lock().unwrap().topics[0].skills_state = SkillsState::Proposed;
    assert!(
        !f.record("s1", EvidenceVerdict::Incorrect, in_chat(3, 101))
            .await
    );
    assert_eq!(f.rows(), 0);
    assert_eq!(f.skill("s1").level, lvl(3));
}

#[tokio::test]
async fn a_chat_answer_is_dated_by_its_message_not_by_the_time_of_the_grading() {
    let f = fixture(TargetLevel::Four).await;
    let recorded = f
        .checks
        .record_outcome(
            USER,
            &f.topic(),
            SurpriseOutcome {
                skill_key: key("s1"),
                verdict: EvidenceVerdict::Incorrect,
                probe: Probe::Standard,
                session: in_chat(3, 100),
                // The time of the message the person wrote, an hour before the
                // grading got done (a retry or the `tutor_grading` job).
                answered_at: NOW - Duration::hours(1),
            },
        )
        .await
        .unwrap();
    assert!(recorded);
    assert_eq!(
        f.evidence_of("s1").await[0].evidence.created_at,
        NOW - Duration::hours(1)
    );
    assert_eq!(f.pick_chat().await, None);
}

#[tokio::test]
async fn an_answer_is_recorded_once() {
    let f = fixture(TargetLevel::Four).await;
    assert!(
        f.record("s1", EvidenceVerdict::Incorrect, in_lesson(2, 100))
            .await
    );
    assert!(
        !f.record("s1", EvidenceVerdict::Incorrect, in_lesson(2, 100))
            .await
    );
    assert!(
        f.record("s2", EvidenceVerdict::Correct, in_chat(3, 200))
            .await
    );
    assert!(
        !f.record("s2", EvidenceVerdict::Correct, in_chat(3, 200))
            .await
    );
    assert_eq!(f.rows(), 2);
    assert_eq!(f.skill("s1").level, lvl(2), "demoted once");
}

#[tokio::test]
async fn an_unknown_or_retired_skill_writes_nothing() {
    let f = fixture(TargetLevel::Four).await;
    assert!(
        !f.record("ghost", EvidenceVerdict::Correct, in_lesson(2, 100))
            .await
    );
    f.set("s1", |s| s.status = domain::SkillStatus::Retired);
    assert!(
        !f.record("s1", EvidenceVerdict::Correct, in_lesson(2, 101))
            .await
    );
    assert_eq!(f.rows(), 0);
}

#[tokio::test]
async fn a_chat_answer_moves_the_chat_gap() {
    let f = fixture(TargetLevel::Four).await;
    assert!(f.pick_chat().await.is_some());
    assert!(
        f.record("s0", EvidenceVerdict::Correct, in_chat(3, 100))
            .await
    );
    assert_eq!(f.pick_chat().await, None);
    assert!(
        f.pick_lesson().await.is_some(),
        "the lesson pick has no chat gap"
    );
}

#[tokio::test]
async fn a_pass_at_level_4_counts_for_level_5_with_the_probe() {
    // target 5, level 4, an edge-case pass two days ago: a teach-back pass climbs.
    let f = fixture(TargetLevel::Five).await;
    f.set("s0", |s| {
        s.level = lvl(4);
        s.level_changed_at = Some(NOW - Duration::days(5));
    });
    f.seed(
        30,
        "s0",
        EvidenceSource::Exercise,
        Probe::EdgeCase,
        lesson_session(1),
        NOW - Duration::days(2),
    )
    .await;
    let asked = f.pick_lesson().await.unwrap();
    assert_eq!(asked.probe, Probe::TeachBack);
    let recorded = f
        .checks
        .record_outcome(
            USER,
            &f.topic(),
            SurpriseOutcome {
                skill_key: asked.skill_key,
                verdict: EvidenceVerdict::Correct,
                probe: asked.probe,
                session: in_lesson(2, 100),
                answered_at: NOW,
            },
        )
        .await
        .unwrap();
    assert!(recorded);
    assert_eq!(f.skill("s0").level, lvl(5));
}
