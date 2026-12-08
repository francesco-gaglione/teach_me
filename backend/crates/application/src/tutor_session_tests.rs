//! Tutor session lifecycle (`chat.md` §6.1) over in-memory fakes.

use std::sync::Arc;

use domain::{
    AssessmentKind, ChatMessage, FolderId, Mission, MissionContent, OpenedFrom, Probe, SkillDraft,
    SkillKey, SkillLevel, SkillRepository, SkillTree, SkillsState, SlotKind, SlotStatus,
    TargetLevel, Topic, TopicId, TopicMode, TopicTitle, TutorMode, TutorSession, TutorSessionId,
    TutorSessionStatus, UserId,
};
use time::macros::datetime;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::error::{AppError, ConflictReason};
use crate::fakes::{MemRepo, RecordingEvents, SeqIds, TestClock};
use crate::{SkillEvidence, SurpriseChecks, TutorSessionService, surprise_rubric};

const USER: UserId = UserId::OWNER;
const NOW: OffsetDateTime = datetime!(2026-12-05 12:00:00 UTC);

fn topic_id() -> TopicId {
    TopicId::new(Uuid::from_u128(1))
}

fn key(s: &str) -> SkillKey {
    SkillKey::parse(s).unwrap()
}

struct Env {
    repo: Arc<MemRepo>,
    clock: Arc<TestClock>,
    events: Arc<RecordingEvents>,
    sessions: TutorSessionService,
}

/// A socratic topic with a confirmed map (four skills at level 3, so a
/// surprise candidate exists) and a confirmed mission.
async fn env() -> Env {
    let repo = Arc::new(MemRepo::default());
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
    topic.target_level = TargetLevel::default();
    repo.0.lock().unwrap().topics.push(topic);
    let draft = |k: &str| SkillDraft {
        key: k.into(),
        name: k.into(),
        description: format!("what {k} is about"),
    };
    let tree = SkillTree::flat(
        &title,
        vec![draft("s0"), draft("s1"), draft("s2"), draft("s3")],
    )
    .unwrap();
    repo.replace_tree(USER, topic_id(), tree.branches())
        .await
        .unwrap();
    let content = MissionContent::parse(
        "Learn Rust",
        "I know C",
        &["Own a crate".to_owned()],
        &[],
        &[],
    )
    .unwrap();
    let mut mission = Mission::draft(topic_id(), 1, content, NOW);
    mission.confirm(NOW).unwrap();
    repo.0.lock().unwrap().missions.push(mission);
    let clock = Arc::new(TestClock::new(NOW));
    let recorder = Arc::new(SkillEvidence::new(
        repo.clone(),
        repo.clone(),
        clock.clone(),
        Arc::new(SeqIds::default()),
        Arc::new(crate::DiagnosisHistory::new(
            repo.clone(),
            repo.clone(),
            repo.clone(),
        )),
    ));
    let surprise = Arc::new(SurpriseChecks::new(
        repo.clone(),
        repo.clone(),
        recorder,
        clock.clone(),
    ));
    let events = Arc::new(RecordingEvents::default());
    let sessions = TutorSessionService::new(
        repo.clone(),
        repo.clone(),
        repo.clone(),
        repo.clone(),
        repo.clone(),
        surprise,
        events.clone(),
        clock.clone(),
        Arc::new(SeqIds::default()),
        crate::fakes::job_service(&repo, events.clone(), clock.clone()),
    );
    let e = Env {
        repo,
        clock,
        events,
        sessions,
    };
    e.set_levels(3);
    e
}

impl Env {
    fn set_levels(&self, level: u8) {
        for b in &mut self.repo.0.lock().unwrap().skill_trees[0].1 {
            for s in &mut b.skills {
                s.level = SkillLevel::new(level).unwrap();
                s.peak_level = s.level;
            }
        }
    }

    fn mutate_topic(&self, change: impl FnOnce(&mut Topic)) {
        change(&mut self.repo.0.lock().unwrap().topics[0]);
    }

    async fn open(&self, from: OpenedFrom) -> crate::OpenedSession {
        self.sessions.open(USER, topic_id(), from).await.unwrap()
    }

    fn stored(&self) -> Vec<TutorSession> {
        let s = self.repo.0.lock().unwrap();
        s.tutor_sessions.iter().map(|(_, x)| x.clone()).collect()
    }

    /// The `session_updated` events, in order, with the topic they went to.
    fn session_events(&self) -> Vec<(TopicId, TutorSession)> {
        self.events
            .snapshot()
            .into_iter()
            .filter_map(|ev| match ev.payload {
                domain::TopicEventPayload::SessionUpdated(s) => Some((ev.topic_id, s)),
                _ => None,
            })
            .collect()
    }

    fn open_count(&self) -> usize {
        self.stored().iter().filter(|s| s.is_open()).count()
    }

    fn slots(&self) -> Vec<domain::Slot> {
        let s = self.repo.0.lock().unwrap();
        s.tutor_slots.iter().map(|(_, x)| x.clone()).collect()
    }

    fn status_of(&self, id: TutorSessionId) -> TutorSessionStatus {
        self.stored().iter().find(|s| s.id == id).unwrap().status
    }
}

fn is_conflict(e: &AppError, reason: ConflictReason) -> bool {
    matches!(e, AppError::Conflict(r) if *r == reason)
}

// ------------------------------------------------------------ the mode

#[tokio::test]
async fn a_topic_without_a_confirmed_mission_opens_an_interview() {
    let e = env().await;
    e.repo.0.lock().unwrap().missions.clear();
    for from in [OpenedFrom::Topic, OpenedFrom::AskAgent] {
        let opened = e.open(from).await;
        assert!(opened.created);
        assert_eq!(opened.session.mode, TutorMode::Interview);
        assert_eq!(opened.session.opened_from, from);
        assert_eq!(opened.session.status, TutorSessionStatus::Active);
        assert_eq!(e.slots().len(), 0);
    }
}

#[tokio::test]
async fn opening_the_topic_offers_a_surprise_with_its_single_slot() {
    let e = env().await;
    let opened = e.open(OpenedFrom::Topic).await;
    assert!(opened.created);
    assert_eq!(opened.session.mode, TutorMode::Surprise);
    assert!(!opened.session.for_recheck);
    let slots = e.slots();
    assert_eq!(slots.len(), 1);
    let slot = &slots[0];
    assert_eq!(slot.session_id, opened.session.id);
    assert_eq!(slot.position, 0);
    assert_eq!(slot.plan.kind, SlotKind::Surprise);
    assert_eq!(slot.plan.skill_key, Some(key("s0")));
    assert_eq!(slot.plan.probe, Probe::Standard);
    assert_eq!(slot.status, SlotStatus::Open);
    assert_eq!(slot.question_text, None);
    let rubric = slot.plan.rubric.as_deref().unwrap();
    assert!(rubric.contains("what s0 is about"), "{rubric}");
}

#[tokio::test]
async fn the_other_openings_get_a_free_session() {
    let e = env().await;
    for from in [OpenedFrom::AskAgent, OpenedFrom::TalkToTutor] {
        let opened = e.open(from).await;
        assert_eq!(opened.session.mode, TutorMode::Free, "{from:?}");
        assert_eq!(e.slots().len(), 0);
    }
}

#[tokio::test]
async fn opening_the_topic_without_a_candidate_or_in_standard_mode_is_free() {
    let e = env().await;
    e.set_levels(1);
    assert_eq!(
        e.open(OpenedFrom::Topic).await.session.mode,
        TutorMode::Free
    );

    let e = env().await;
    e.mutate_topic(|t| t.tutoring_mode = TopicMode::Standard);
    assert_eq!(
        e.open(OpenedFrom::Topic).await.session.mode,
        TutorMode::Free
    );
    assert_eq!(e.slots().len(), 0);
}

// -------------------------------------------------- resume and replace

#[tokio::test]
async fn an_open_exam_session_is_resumed_not_replaced() {
    let e = env().await;
    let diagnostic = e
        .sessions
        .start_diagnostic(USER, topic_id(), key("main"))
        .await
        .unwrap();
    let again = e.open(OpenedFrom::Topic).await;
    assert!(!again.created);
    assert_eq!(again.session.id, diagnostic.id);
    assert_eq!(e.stored().len(), 1);
}

#[tokio::test]
async fn a_recheck_surprise_session_is_resumed_but_a_plain_one_is_not() {
    let e = env().await;
    let recheck = e
        .sessions
        .start_recheck(USER, topic_id(), &key("s1"))
        .await
        .unwrap();
    assert!(recheck.for_recheck);
    let again = e.open(OpenedFrom::Topic).await;
    assert!(!again.created);
    assert_eq!(again.session.id, recheck.id);

    // A plain surprise session (offered on opening) is finished by the next
    // opening, and its unanswered slot is voided.
    let e = env().await;
    let first = e.open(OpenedFrom::Topic).await.session;
    assert_eq!(first.mode, TutorMode::Surprise);
    let second = e.open(OpenedFrom::AskAgent).await;
    assert!(second.created);
    assert_ne!(second.session.id, first.id);
    assert_eq!(e.status_of(first.id), TutorSessionStatus::Finished);
    assert_eq!(e.slots()[0].status, SlotStatus::Void);
    assert_eq!(e.open_count(), 1);
}

#[tokio::test]
async fn a_free_session_is_finished_by_the_next_one_with_an_empty_result() {
    let e = env().await;
    let first = e.open(OpenedFrom::AskAgent).await.session;
    let second = e.open(OpenedFrom::TalkToTutor).await.session;
    assert_ne!(first.id, second.id);
    let stored = e.stored();
    let old = stored.iter().find(|s| s.id == first.id).unwrap();
    assert_eq!(old.status, TutorSessionStatus::Finished);
    assert!(old.finished_at.is_some());
    let result = old.result.as_ref().unwrap();
    assert_eq!(result.passed, None);
    assert_eq!(result.level_changes.len(), 0);
    assert_eq!(result.pending_count, 0);
    assert_eq!(e.open_count(), 1);
}

#[tokio::test]
async fn a_session_closed_meanwhile_does_not_fail_the_start_that_replaces_it() {
    let e = env().await;
    let first = e.open(OpenedFrom::AskAgent).await.session;
    // Another request abandons it between our read and our write.
    e.repo.0.lock().unwrap().abandon_on_slots_reads = 1;
    let second = e.open(OpenedFrom::TalkToTutor).await.session;
    assert_ne!(first.id, second.id);
    assert_eq!(e.status_of(first.id), TutorSessionStatus::Abandoned);
    assert_eq!(e.open_count(), 1);
}

// ------------------------------------------------- current and idleness

#[tokio::test]
async fn current_is_not_found_without_an_open_session() {
    let e = env().await;
    let r = e.sessions.current(USER, topic_id()).await;
    assert!(matches!(r, Err(AppError::NotFound)), "{r:?}");
    let opened = e.open(OpenedFrom::AskAgent).await.session;
    let current = e.sessions.current(USER, topic_id()).await.unwrap();
    assert_eq!(current.id, opened.id);
    // A closed session is not current.
    e.sessions
        .abandon(USER, topic_id(), opened.id)
        .await
        .unwrap();
    let r = e.sessions.current(USER, topic_id()).await;
    assert!(matches!(r, Err(AppError::NotFound)), "{r:?}");
}

#[tokio::test]
async fn a_session_idle_for_more_than_24_hours_is_abandoned_when_read() {
    let e = env().await;
    let opened = e.open(OpenedFrom::Topic).await.session;
    // Exactly 24 hours is not idle yet.
    e.clock.set(NOW + Duration::hours(24));
    assert_eq!(
        e.sessions.current(USER, topic_id()).await.unwrap().id,
        opened.id
    );
    e.clock
        .set(NOW + Duration::hours(24) + Duration::seconds(1));
    let r = e.sessions.current(USER, topic_id()).await;
    assert!(matches!(r, Err(AppError::NotFound)), "{r:?}");
    assert_eq!(e.status_of(opened.id), TutorSessionStatus::Abandoned);
    // Nothing is deleted: the session stays, its slot is void.
    assert_eq!(e.stored().len(), 1);
    assert_eq!(e.slots()[0].status, SlotStatus::Void);
}

#[tokio::test]
async fn a_message_restarts_the_idle_clock() {
    let e = env().await;
    let opened = e.open(OpenedFrom::AskAgent).await.session;
    e.clock.set(NOW + Duration::hours(23));
    e.sessions.touch(USER, opened.id).await;
    e.clock.set(NOW + Duration::hours(46));
    assert!(
        e.sessions
            .live_session(USER, topic_id())
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn an_idle_exam_session_does_not_block_a_new_start() {
    let e = env().await;
    let old = e
        .sessions
        .start_diagnostic(USER, topic_id(), key("main"))
        .await
        .unwrap();
    e.clock.set(NOW + Duration::hours(25));
    let new = e
        .sessions
        .start_diagnostic(USER, topic_id(), key("main"))
        .await
        .unwrap();
    assert_ne!(old.id, new.id);
    assert_eq!(e.status_of(old.id), TutorSessionStatus::Abandoned);
}

// ----------------------------------------------------------- abandon

#[tokio::test]
async fn abandon_closes_the_session_and_a_second_abandon_is_a_conflict() {
    let e = env().await;
    let opened = e.open(OpenedFrom::Topic).await.session;
    let abandoned = e
        .sessions
        .abandon(USER, topic_id(), opened.id)
        .await
        .unwrap();
    assert_eq!(abandoned.status, TutorSessionStatus::Abandoned);
    assert!(abandoned.finished_at.is_some());
    assert_eq!(e.slots()[0].status, SlotStatus::Void);
    let r = e.sessions.abandon(USER, topic_id(), opened.id).await;
    assert!(
        is_conflict(r.as_ref().unwrap_err(), ConflictReason::SessionClosed),
        "{r:?}"
    );

    // A finished session is closed too.
    let first = e.open(OpenedFrom::AskAgent).await.session;
    e.open(OpenedFrom::AskAgent).await;
    let r = e.sessions.abandon(USER, topic_id(), first.id).await;
    assert!(
        is_conflict(r.as_ref().unwrap_err(), ConflictReason::SessionClosed),
        "{r:?}"
    );
}

#[tokio::test]
async fn abandon_of_a_session_of_another_topic_or_user_is_not_found() {
    let e = env().await;
    let opened = e.open(OpenedFrom::AskAgent).await.session;
    let other_topic = TopicId::new(Uuid::from_u128(2));
    let mut t = e.repo.0.lock().unwrap().topics[0].clone();
    t.id = other_topic;
    t.title = TopicTitle::parse("Other").unwrap();
    e.repo.0.lock().unwrap().topics.push(t);
    let r = e.sessions.abandon(USER, other_topic, opened.id).await;
    assert!(matches!(r, Err(AppError::NotFound)), "{r:?}");

    let stranger = UserId::new(Uuid::from_u128(99));
    let r = e.sessions.abandon(stranger, topic_id(), opened.id).await;
    assert!(matches!(r, Err(AppError::NotFound)), "{r:?}");
    let r = e.sessions.current(stranger, topic_id()).await;
    assert!(matches!(r, Err(AppError::NotFound)), "{r:?}");
    let r = e
        .sessions
        .open(stranger, topic_id(), OpenedFrom::Topic)
        .await;
    assert!(matches!(r, Err(AppError::NotFound)), "{r:?}");
    assert_eq!(e.status_of(opened.id), TutorSessionStatus::Active);
}

#[tokio::test]
async fn abandoning_keeps_the_evidence() {
    let e = env().await;
    let opened = e.open(OpenedFrom::AskAgent).await.session;
    let rows = e.repo.0.lock().unwrap().evidence.len();
    e.sessions
        .abandon(USER, topic_id(), opened.id)
        .await
        .unwrap();
    assert_eq!(e.repo.0.lock().unwrap().evidence.len(), rows);
}

// ----------------------------------------------------- start and slots

#[tokio::test]
async fn an_exam_session_blocks_the_start_of_another() {
    let e = env().await;
    e.sessions
        .start_diagnostic(USER, topic_id(), key("main"))
        .await
        .unwrap();
    let r = e.sessions.start_recheck(USER, topic_id(), &key("s0")).await;
    assert!(
        is_conflict(r.as_ref().unwrap_err(), ConflictReason::SessionActive),
        "{r:?}"
    );
    assert_eq!(e.stored().len(), 1);
}

#[tokio::test]
async fn a_recheck_for_a_skill_that_is_gone_is_refused_and_leaves_no_session() {
    let e = env().await;
    let r = e
        .sessions
        .start_recheck(USER, topic_id(), &key("missing"))
        .await;
    assert!(
        is_conflict(r.as_ref().unwrap_err(), ConflictReason::NotNextStep),
        "{r:?}"
    );
    assert_eq!(e.stored().len(), 0);
}

#[tokio::test]
async fn a_session_whose_slot_cannot_be_stored_is_abandoned() {
    let e = env().await;
    e.repo.0.lock().unwrap().fail_slot_writes = 1;
    let r = e.sessions.open(USER, topic_id(), OpenedFrom::Topic).await;
    assert!(matches!(r, Err(AppError::Storage(_))), "{r:?}");
    assert_eq!(e.open_count(), 0);
    assert_eq!(e.stored()[0].status, TutorSessionStatus::Abandoned);
    // The topic can open another one.
    assert!(
        e.sessions
            .open(USER, topic_id(), OpenedFrom::AskAgent)
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn a_refused_recheck_leaves_the_free_session_open() {
    let e = env().await;
    let free = e.open(OpenedFrom::AskAgent).await.session;
    let r = e
        .sessions
        .start_recheck(USER, topic_id(), &key("missing"))
        .await;
    assert!(
        is_conflict(r.as_ref().unwrap_err(), ConflictReason::NotNextStep),
        "{r:?}"
    );
    assert_eq!(e.status_of(free.id), TutorSessionStatus::Active);
    assert_eq!(e.stored().len(), 1);
    assert!(e.session_events().iter().all(|(_, s)| s.id == free.id));
    assert_eq!(e.session_events().len(), 1, "only the creation");
}

// ------------------------------------------------------ concurrent starts

fn winner(mode: TutorMode, id: u128) -> TutorSession {
    TutorSession::new(
        TutorSessionId::new(Uuid::from_u128(id)),
        topic_id(),
        mode,
        OpenedFrom::AskAgent,
        NOW,
    )
    .unwrap()
}

#[tokio::test]
async fn losing_the_race_to_a_free_session_still_answers_created() {
    let e = env().await;
    let won = winner(TutorMode::Free, 900);
    e.repo.0.lock().unwrap().race_winner = Some(won.clone());
    let opened = e.open(OpenedFrom::AskAgent).await;
    assert_eq!(opened.session.id, won.id);
    assert!(opened.created);
}

#[tokio::test]
async fn losing_the_race_to_an_exam_session_resumes_it() {
    let e = env().await;
    let won = TutorSession::diagnostic(
        TutorSessionId::new(Uuid::from_u128(901)),
        topic_id(),
        key("main"),
        OpenedFrom::NextStep,
        NOW,
    );
    e.repo.0.lock().unwrap().race_winner = Some(won.clone());
    let opened = e.open(OpenedFrom::AskAgent).await;
    assert_eq!(opened.session.id, won.id);
    assert!(!opened.created);
}

#[tokio::test]
async fn the_loser_of_two_concurrent_starts_gets_session_active() {
    let e = env().await;
    // The other request's diagnostic is stored between our check and our insert.
    let won = TutorSession::diagnostic(
        TutorSessionId::new(Uuid::from_u128(902)),
        topic_id(),
        key("main"),
        OpenedFrom::NextStep,
        NOW,
    );
    e.repo.0.lock().unwrap().race_winner = Some(won);
    let r = e
        .sessions
        .start_diagnostic(USER, topic_id(), key("main"))
        .await;
    assert!(
        is_conflict(r.as_ref().unwrap_err(), ConflictReason::SessionActive),
        "{r:?}"
    );
    assert_eq!(e.open_count(), 1);
}

// --------------------------------------------------------------- events

#[tokio::test]
async fn a_session_is_announced_when_created_finished_and_abandoned() {
    let e = env().await;
    let first = e.open(OpenedFrom::AskAgent).await.session;
    // A second opening finishes the free one and creates another.
    let second = e.open(OpenedFrom::AskAgent).await.session;
    e.sessions
        .abandon(USER, topic_id(), second.id)
        .await
        .unwrap();
    let seen: Vec<_> = e
        .session_events()
        .into_iter()
        .map(|(_, s)| (s.id, s.status))
        .collect();
    assert_eq!(
        seen,
        vec![
            (first.id, TutorSessionStatus::Active),
            (first.id, TutorSessionStatus::Finished),
            (second.id, TutorSessionStatus::Active),
            (second.id, TutorSessionStatus::Abandoned),
        ]
    );
    assert!(e.session_events().iter().all(|(t, _)| *t == topic_id()));
}

#[tokio::test]
async fn the_lazy_idle_abandon_is_announced() {
    let e = env().await;
    let opened = e.open(OpenedFrom::AskAgent).await.session;
    e.clock.set(NOW + Duration::hours(25));
    assert!(
        e.sessions
            .live_session(USER, topic_id())
            .await
            .unwrap()
            .is_none()
    );
    let last = e.session_events().pop().unwrap().1;
    assert_eq!(
        (last.id, last.status),
        (opened.id, TutorSessionStatus::Abandoned)
    );
}

#[tokio::test]
async fn a_session_whose_slot_fails_is_announced_closed_and_nothing_else() {
    let e = env().await;
    e.repo.0.lock().unwrap().fail_slot_writes = 1;
    let _ = e.sessions.open(USER, topic_id(), OpenedFrom::Topic).await;
    let seen = e.session_events();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].1.status, TutorSessionStatus::Abandoned);
}

#[test]
fn the_surprise_rubric_is_composed_from_the_description_and_the_probe() {
    let standard = surprise_rubric("  Moves and borrows  ", Probe::Standard);
    assert!(standard.contains("Moves and borrows"));
    let edge = surprise_rubric("Moves and borrows", Probe::EdgeCase);
    let teach = surprise_rubric("Moves and borrows", Probe::TeachBack);
    assert!(edge.contains("edge case"), "{edge}");
    assert!(teach.contains("teach"), "{teach}");
    assert_ne!(standard, edge);
    assert_ne!(edge, teach);
    // No description: still a valid, non-empty rubric.
    assert_ne!(surprise_rubric("", Probe::Standard), "");
    // A long description is clamped to the bound of a rubric, so the slot
    // can always be created.
    let long = surprise_rubric(&"é".repeat(5000), Probe::TeachBack);
    assert_eq!(long.chars().count(), domain::RUBRIC_MAX_CHARS);
}

#[test]
fn only_diagnostic_assessment_and_recheck_surprise_sessions_are_exams() {
    use crate::is_exam_session;
    let make = |mode| {
        TutorSession::new(
            TutorSessionId::new(Uuid::from_u128(7)),
            topic_id(),
            mode,
            OpenedFrom::Topic,
            NOW,
        )
        .unwrap()
    };
    assert!(is_exam_session(&make(TutorMode::Diagnostic)));
    assert!(!is_exam_session(&make(TutorMode::Free)));
    assert!(!is_exam_session(&make(TutorMode::Interview)));
    assert!(!is_exam_session(&make(TutorMode::Surprise)));
    assert!(is_exam_session(
        &make(TutorMode::Surprise).for_recheck().unwrap()
    ));
    let assessment = TutorSession::assessment(
        TutorSessionId::new(Uuid::from_u128(8)),
        topic_id(),
        AssessmentKind::Final,
        None,
        OpenedFrom::NextStep,
        false,
        NOW,
    )
    .unwrap();
    assert!(is_exam_session(&assessment));
}

// ------------------------------------------------------ chat messages

mod messages {
    use super::*;
    use crate::chat_tests::{SLOW, fixture_with};
    use crate::fakes::Step;
    use crate::{ChatService, ChatSettings, TutorPrompts};
    use domain::MessageStatus;

    /// The chat fixture's topic with a sessions service over the same store.
    async fn chat_with_sessions(
        scripts: Vec<Vec<Step>>,
    ) -> (
        crate::chat_tests::Fixture,
        ChatService,
        Arc<TutorSessionService>,
    ) {
        let f = fixture_with(scripts, SLOW, 4, |llm| llm).await;
        let recorder = Arc::new(SkillEvidence::new(
            f.repo.clone(),
            f.repo.clone(),
            f.clock.clone(),
            Arc::new(SeqIds::default()),
            Arc::new(crate::DiagnosisHistory::new(
                f.repo.clone(),
                f.repo.clone(),
                f.repo.clone(),
            )),
        ));
        let surprise = Arc::new(SurpriseChecks::new(
            f.repo.clone(),
            f.repo.clone(),
            recorder,
            f.clock.clone(),
        ));
        let sessions = Arc::new(TutorSessionService::new(
            f.repo.clone(),
            f.repo.clone(),
            f.repo.clone(),
            f.repo.clone(),
            f.repo.clone(),
            surprise.clone(),
            f.events.clone(),
            f.clock.clone(),
            Arc::new(SeqIds::default()),
            crate::fakes::job_service(&f.repo, f.events.clone(), f.clock.clone()),
        ));
        let chat = ChatService::new(
            f.repo.clone(),
            f.repo.clone(),
            f.repo.clone(),
            f.repo.clone(),
            f.events.clone(),
            f.llm.clone(),
            TutorPrompts::embedded(),
            f.clock.clone(),
            Arc::new(SeqIds::default()),
            crate::fakes::owner_keys(),
            ChatSettings::default(),
        )
        .with_sessions(sessions.clone());
        (f, chat, sessions)
    }

    fn message(f: &crate::chat_tests::Fixture, id: domain::MessageId) -> ChatMessage {
        f.stored(id)
    }

    #[tokio::test]
    async fn the_turn_belongs_to_the_open_session_and_touches_it() {
        let (f, chat, sessions) = chat_with_sessions(vec![vec![Step::Delta("ok")]]).await;
        let session = sessions
            .open(USER, f.topic, OpenedFrom::AskAgent)
            .await
            .unwrap()
            .session;
        let start = *f.clock.0.lock().unwrap();
        f.clock.set(start + Duration::hours(2));
        let sent = chat.send(USER, f.topic, Some("ciao")).await.unwrap();
        assert_eq!(sent.user.session_id, Some(session.id));
        assert_eq!(sent.assistant.session_id, Some(session.id));
        f.wait_status(sent.assistant.id, MessageStatus::Complete)
            .await;
        assert_eq!(message(&f, sent.user.id).session_id, Some(session.id));
        assert_eq!(message(&f, sent.assistant.id).session_id, Some(session.id));
        let now = *f.clock.0.lock().unwrap();
        let stored = f.repo.0.lock().unwrap().tutor_sessions[0].1.clone();
        assert_eq!(stored.last_message_at, now);
    }

    #[tokio::test]
    async fn without_an_open_session_the_messages_belong_to_none() {
        let (f, chat, _) = chat_with_sessions(vec![vec![Step::Delta("ok")]]).await;
        let sent = chat.send(USER, f.topic, Some("ciao")).await.unwrap();
        assert_eq!(sent.user.session_id, None);
        assert_eq!(sent.assistant.session_id, None);
        f.wait_status(sent.assistant.id, MessageStatus::Complete)
            .await;
    }

    #[tokio::test]
    async fn a_message_after_24_hours_abandons_the_session_and_joins_none() {
        let (f, chat, sessions) = chat_with_sessions(vec![vec![Step::Delta("ok")]]).await;
        let session = sessions
            .open(USER, f.topic, OpenedFrom::AskAgent)
            .await
            .unwrap()
            .session;
        let start = *f.clock.0.lock().unwrap();
        f.clock.set(start + Duration::hours(25));
        let sent = chat.send(USER, f.topic, Some("ciao")).await.unwrap();
        assert_eq!(sent.user.session_id, None);
        let stored = f.repo.0.lock().unwrap().tutor_sessions[0].1.clone();
        assert_eq!(stored.id, session.id);
        assert_eq!(stored.status, TutorSessionStatus::Abandoned);
        f.wait_status(sent.assistant.id, MessageStatus::Complete)
            .await;
    }
}
