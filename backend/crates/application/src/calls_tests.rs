//! Starting, connecting and ending a call: measured duration, cap,
//! idempotence, isolation.

use std::sync::Arc;

use domain::{
    Call, CallId, CallRepository, FolderId, JobId, Lesson, LessonId, LessonKind, LessonStatus,
    Topic, TopicId, TopicMode, TopicTitle, TtsUsage, UserId,
};
use time::macros::datetime;
use uuid::Uuid;

use crate::audio_queue::tests::{Env, env_external};
use crate::call_live::CallCloseCause;
use crate::calls::{CallService, STALE_AFTER};
use crate::error::{AppError, ConflictReason};
use crate::fakes::{FakeCipher, LessonRow, MemCalls, MemRepo, MemUsers, TestClock, owner_keys};
use crate::llm_keys::LlmKeys;

/// Ids far from the ones the tests seed by hand.
struct HighIds(std::sync::atomic::AtomicU64);

impl domain::IdGenerator for HighIds {
    fn new_id(&self) -> Uuid {
        Uuid::from_u128(
            1_000 + u128::from(self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst)),
        )
    }
}
use domain::Clock;

const USER: UserId = UserId::OWNER;
const THRESHOLD: u32 = 120;

struct Fixture {
    service: CallService,
    calls: Arc<MemCalls>,
    clock: Arc<TestClock>,
    /// Read-aloud with a remote engine capped at [`CHAR_CAP`].
    audio: Env,
}

const LESSON: u128 = 9;

const CHAR_CAP: u64 = 100;
/// The month of the read-aloud fake clock.
const CHAR_MONTH: &str = "2026-11";

/// The user's topic (in English) with one lesson whose document has a block
/// the prompt must show and an exercise with a solution it must not.
fn repo_with_lesson() -> Arc<MemRepo> {
    let repo = Arc::new(MemRepo::default());
    let t0 = datetime!(2026-12-01 10:00:00 UTC);
    let mut topic = Topic::new(
        TopicId::new(Uuid::from_u128(5)),
        USER,
        FolderId::new(Uuid::from_u128(6)),
        TopicTitle::parse("Rust").unwrap(),
        t0,
    );
    topic.language = domain::ContentLanguage::En;
    let mut s = repo.0.lock().unwrap();
    s.topics.push(topic);
    s.lessons.push(LessonRow {
        lesson: Lesson {
            quality_warnings: Vec::new(),
            id: LessonId::new(Uuid::from_u128(LESSON)),
            topic_id: TopicId::new(Uuid::from_u128(5)),
            number: 1,
            title: "Ownership".into(),
            objective: "o".into(),
            estimated_minutes: 5,
            status: LessonStatus::NotStarted,
            catalog_version: 1,
            mission_version: 1,
            tutoring_mode: TopicMode::Standard,
            kind: LessonKind::Lesson,
            branch_key: None,
            skill_keys: vec![],
            assessment_result: None,
            created_at: t0,
            completed_at: None,
        },
        document: serde_json::json!({"blocks": [
            {"id": "h1", "type": "heading", "level": 1, "text": "Borrowing basics"}
        ]}),
        plan: serde_json::json!({}),
        job_id: JobId::new(Uuid::from_u128(7)),
        requests: Vec::new(),
        assessment_ended_at: None,
    });
    drop(s);
    repo
}

fn id(n: u128) -> CallId {
    CallId::new(Uuid::from_u128(n))
}

/// A call that started at 10:00 and has not connected; the clock reads
/// `minutes` later.
async fn fixture(minutes: i64) -> Fixture {
    fixture_with(minutes, owner_keys()).await
}

async fn fixture_with(minutes: i64, keys: Arc<LlmKeys>) -> Fixture {
    let start = datetime!(2026-12-10 10:00:00 UTC);
    let calls = Arc::new(MemCalls::default());
    calls
        .create(&Call::start(
            id(1),
            USER,
            LessonId::new(Uuid::from_u128(9)),
            start,
        ))
        .await
        .unwrap();
    let clock = Arc::new(TestClock::new(start + time::Duration::minutes(minutes)));
    let repo = repo_with_lesson();
    let audio = env_external(CHAR_CAP, true);
    Fixture {
        service: CallService::new(
            calls.clone(),
            repo.clone(),
            repo,
            keys,
            audio.cache.clone(),
            Arc::new(HighIds(0.into())),
            clock.clone(),
            THRESHOLD,
        ),
        calls,
        clock,
        audio,
    }
}

/// Marks a seeded call connected `seconds` before the clock's now.
async fn connected_for(f: &Fixture, n: u128, seconds: i64) {
    let at = f.clock.now() - time::Duration::seconds(seconds);
    // Seeded directly: the connection limit is not what these tests are about.
    let not_before = datetime!(2026-12-10 00:00:00 UTC);
    assert!(
        f.calls
            .mark_connected(USER, id(n), at, not_before)
            .await
            .unwrap()
    );
}

async fn stored(f: &Fixture, n: u128) -> Call {
    f.calls.get(USER, id(n)).await.unwrap().unwrap()
}

#[tokio::test]
async fn a_normal_end_measures_from_the_connection_not_the_start() {
    let f = fixture(15).await;
    connected_for(&f, 1, 600).await;
    let ended = f.service.end(USER, id(1)).await.unwrap();
    assert_eq!(ended.duration_seconds, 600);
    assert_eq!(ended.minutes_used_this_month, 10);
    assert_eq!(ended.monthly_threshold_minutes, THRESHOLD);
    assert!(!ended.over_threshold);
    assert_eq!(stored(&f, 1).await.ended_at, Some(f.clock.now()));
}

#[tokio::test]
async fn the_measured_duration_is_capped_at_the_limit_and_never_negative() {
    for (seconds, expected) in [(2000, 1800), (-300, 0)] {
        let f = fixture(34).await;
        connected_for(&f, 1, seconds).await;
        let ended = f.service.end(USER, id(1)).await.unwrap();
        assert_eq!(ended.duration_seconds, expected);
    }
}

#[tokio::test]
async fn a_call_that_never_connected_lasts_zero() {
    let f = fixture(10).await;
    let ended = f.service.end(USER, id(1)).await.unwrap();
    assert_eq!(ended.duration_seconds, 0);
    assert_eq!(ended.minutes_used_this_month, 0);
}

#[tokio::test]
async fn a_call_takes_one_connection_and_none_once_closed() {
    let f = fixture(1).await;
    f.service.mark_connected(USER, id(1)).await.unwrap();
    assert_eq!(stored(&f, 1).await.connected_at, Some(f.clock.now()));
    let again = f.service.mark_connected(USER, id(1)).await.unwrap_err();
    assert!(
        matches!(
            again,
            AppError::Conflict(ConflictReason::CallNotConnectable)
        ),
        "{again:?}"
    );

    let f = fixture(1).await;
    f.service.end(USER, id(1)).await.unwrap();
    let closed = f.service.mark_connected(USER, id(1)).await.unwrap_err();
    assert!(matches!(closed, AppError::Conflict(_)), "{closed:?}");
    assert_eq!(stored(&f, 1).await.connected_at, None);
}

#[tokio::test]
async fn a_call_connects_only_within_five_minutes_of_its_start() {
    let f = fixture(5).await;
    f.service.mark_connected(USER, id(1)).await.unwrap();

    let f = fixture(5).await;
    f.clock.set(f.clock.now() + time::Duration::milliseconds(1));
    let late = f.service.mark_connected(USER, id(1)).await.unwrap_err();
    assert!(
        matches!(late, AppError::Conflict(ConflictReason::CallNotConnectable)),
        "{late:?}"
    );
    assert_eq!(stored(&f, 1).await.connected_at, None);
}

#[tokio::test]
async fn a_connection_is_told_when_someone_else_closes_the_call() {
    let f = fixture(1).await;
    let started = f.service.start(USER, lesson_id()).await.unwrap().unwrap();
    let call = started.call_id;
    let (setup, mut closed) = f.service.connect(USER, call, None).await.unwrap();
    assert_eq!(setup.user, USER);
    assert_ne!(setup.prompt, "");
    let again = f.service.connect(USER, call, None).await;
    assert!(matches!(again, Err(AppError::Conflict(_))));
    assert!(closed.try_recv().is_err());
    f.service.end(USER, call).await.unwrap();
    assert_eq!(closed.try_recv().unwrap(), CallCloseCause::App);
}

#[tokio::test]
async fn the_stale_pass_stops_a_connected_call() {
    let f = fixture(1).await;
    let call = f
        .service
        .start(USER, lesson_id())
        .await
        .unwrap()
        .unwrap()
        .call_id;
    let (_, mut closed) = f.service.connect(USER, call, None).await.unwrap();
    f.clock
        .set(f.clock.now() + STALE_AFTER + time::Duration::seconds(1));
    f.service.close_stale().await.unwrap();
    assert_eq!(closed.try_recv().unwrap(), CallCloseCause::Stale);
}

#[tokio::test]
async fn a_call_without_a_held_prompt_cannot_connect_and_a_foreign_one_is_unknown() {
    // Seeded directly, so no prompt is held: what a restart leaves.
    let f = fixture(1).await;
    let lost = f.service.connect(USER, id(1), None).await;
    assert!(matches!(lost, Err(AppError::Conflict(_))));
    assert_eq!(stored(&f, 1).await.connected_at, None);
    let other = UserId::new(Uuid::from_u128(77));
    let foreign = f.service.connect(other, id(1), None).await;
    assert!(matches!(foreign, Err(AppError::NotFound)));
}

/// A connect that is given up while the repository has not answered.
async fn abandoned_connect(f: &Fixture, call: CallId, after_the_mark: bool) {
    *f.calls.stall_mark.lock().unwrap() = Some(after_the_mark);
    let connect = f.service.connect(USER, call, None);
    let given_up = tokio::time::timeout(std::time::Duration::from_millis(10), connect).await;
    assert!(given_up.is_err());
    // The clean-up runs in its own task.
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn a_cancelled_connect_that_marked_the_call_ends_it() {
    let f = fixture(1).await;
    let call = f
        .service
        .start(USER, lesson_id())
        .await
        .unwrap()
        .unwrap()
        .call_id;
    abandoned_connect(&f, call, true).await;
    let stored = f.calls.get(USER, call).await.unwrap().unwrap();
    assert!(stored.connected_at.is_some() && !stored.is_open());
}

#[tokio::test]
async fn a_cancelled_connect_that_did_not_mark_the_call_frees_it() {
    let f = fixture(1).await;
    let call = f
        .service
        .start(USER, lesson_id())
        .await
        .unwrap()
        .unwrap()
        .call_id;
    abandoned_connect(&f, call, false).await;
    assert!(f.calls.get(USER, call).await.unwrap().unwrap().is_open());
    f.service.connect(USER, call, None).await.unwrap();
}

#[tokio::test]
async fn a_repeated_end_returns_the_stored_values_and_changes_nothing() {
    let f = fixture(15).await;
    connected_for(&f, 1, 734).await;
    let first = f.service.end(USER, id(1)).await.unwrap();
    let call = stored(&f, 1).await;
    f.clock.set(datetime!(2026-12-10 11:00:00 UTC));
    let second = f.service.end(USER, id(1)).await.unwrap();
    assert_eq!(first, second);
    assert_eq!(second.minutes_used_this_month, 13);
    assert_eq!(stored(&f, 1).await, call);
}

#[tokio::test]
async fn a_lost_race_answers_with_what_the_winner_stored() {
    let f = fixture(20).await;
    *f.calls.race.lock().unwrap() = Some(120);
    let ended = f.service.end(USER, id(1)).await.unwrap();
    assert_eq!(ended.duration_seconds, 120);
    assert_eq!(ended.minutes_used_this_month, 2);
}

/// A closed call of `seconds` seconds, earlier in the month.
async fn closed_before(f: &Fixture, n: u128, seconds: u32) {
    let at = datetime!(2026-12-02 10:00:00 UTC);
    let mut call = Call::start(id(n), USER, lesson_id(), at);
    call.ended_at = Some(at);
    call.duration_seconds = Some(seconds);
    f.calls.create(&call).await.unwrap();
}

#[tokio::test]
async fn reaching_the_threshold_flags_it() {
    let f = fixture(20).await;
    closed_before(&f, 2, 110 * 60).await;
    connected_for(&f, 1, 600).await;
    let ended = f.service.end(USER, id(1)).await.unwrap();
    assert_eq!(ended.minutes_used_this_month, 120);
    assert!(ended.over_threshold);
}

#[tokio::test]
async fn availability_counts_only_the_closed_calls_of_the_user() {
    let f = fixture(20).await;
    let before = f.service.availability(USER).await.unwrap().unwrap();
    assert_eq!(before.minutes_used_this_month, 0);
    assert_eq!(before.monthly_threshold_minutes, 120);
    assert!(!before.over_threshold);
    connected_for(&f, 1, 600).await;
    f.service.end(USER, id(1)).await.unwrap();
    let after = f.service.availability(USER).await.unwrap().unwrap();
    assert_eq!(after.minutes_used_this_month, 10);
    let other = UserId::new(Uuid::from_u128(77));
    assert_eq!(
        f.service
            .availability(other)
            .await
            .unwrap()
            .unwrap()
            .minutes_used_this_month,
        0
    );
}

#[tokio::test]
async fn a_call_of_another_user_or_a_missing_one_is_not_found() {
    let f = fixture(1).await;
    let other = UserId::new(Uuid::from_u128(77));
    for (user, call) in [(other, id(1)), (USER, id(2))] {
        let err = f.service.end(user, call).await.unwrap_err();
        assert!(matches!(err, AppError::NotFound), "{err:?}");
        let err = f.service.mark_connected(user, call).await.unwrap_err();
        assert!(matches!(err, AppError::NotFound), "{err:?}");
    }
    let call = stored(&f, 1).await;
    assert!(call.is_open() && call.connected_at.is_none());
}

#[tokio::test]
async fn a_stale_call_that_never_connected_is_closed_with_zero() {
    let f = fixture(40).await;
    assert_eq!(f.service.close_stale().await.unwrap(), 1);
    let call = stored(&f, 1).await;
    assert_eq!(call.duration_seconds, Some(0));
    assert_eq!(call.ended_at, Some(f.clock.now()));
}

#[tokio::test]
async fn a_stale_connected_call_takes_the_measured_duration_capped() {
    for (seconds, expected) in [(900, 900), (2400, 1800)] {
        let f = fixture(40).await;
        connected_for(&f, 1, seconds).await;
        f.service.close_stale().await.unwrap();
        assert_eq!(stored(&f, 1).await.duration_seconds, Some(expected));
    }
}

#[tokio::test]
async fn a_call_open_for_less_than_the_margin_is_left_alone() {
    let f = fixture(34).await;
    assert_eq!(f.service.close_stale().await.unwrap(), 0);
    assert!(stored(&f, 1).await.is_open());
}

#[tokio::test]
async fn an_end_after_the_pass_answers_with_the_stored_values() {
    let f = fixture(40).await;
    connected_for(&f, 1, 900).await;
    f.service.close_stale().await.unwrap();
    f.clock.set(datetime!(2026-12-10 12:00:00 UTC));
    assert_eq!(f.service.close_stale().await.unwrap(), 0);
    let ended = f.service.end(USER, id(1)).await.unwrap();
    assert_eq!(ended.duration_seconds, 900);
    assert_eq!(ended.minutes_used_this_month, 15);
}

fn lesson_id() -> LessonId {
    LessonId::new(Uuid::from_u128(LESSON))
}

async fn open_count(f: &Fixture) -> usize {
    f.calls
        .open_started_before(f.clock.now())
        .await
        .unwrap()
        .len()
}

#[tokio::test]
async fn starting_stores_an_open_call() {
    let f = fixture(40).await;
    let started = f.service.start(USER, lesson_id()).await.unwrap().unwrap();
    assert_eq!(started.max_duration_seconds, 1800);
    assert_eq!(started.started_at, f.clock.now());
    let stored = f.calls.get(USER, started.call_id).await.unwrap().unwrap();
    assert_eq!(stored.lesson_id, Some(lesson_id()));
    assert_eq!(stored.started_at, f.clock.now());
    assert_eq!(stored.ended_at, None);
    assert_eq!(stored.connected_at, None);
}

#[tokio::test]
async fn a_user_without_an_llm_key_gets_llm_key_missing_and_no_call() {
    let keyless = Arc::new(LlmKeys::new(MemUsers::with_owner(), Arc::new(FakeCipher)));
    let f = fixture_with(40, keyless).await;
    let before = open_count(&f).await;
    let err = f.service.start(USER, lesson_id()).await.unwrap_err();
    assert!(matches!(err, AppError::LlmKeyMissing), "{err:?}");
    assert_eq!(open_count(&f).await, before);
}

#[tokio::test]
async fn another_users_lesson_is_not_found_and_stores_no_call() {
    let f = fixture(40).await;
    let other = UserId::new(Uuid::from_u128(77));
    let err = f.service.start(other, lesson_id()).await.unwrap_err();
    assert!(matches!(err, AppError::NotFound));
    let missing = f
        .service
        .start(USER, LessonId::new(Uuid::from_u128(404)))
        .await
        .unwrap_err();
    assert!(matches!(missing, AppError::NotFound));
    assert_eq!(open_count(&f).await, 1);
}

#[tokio::test]
async fn the_minutes_are_those_before_this_call_and_reach_the_threshold() {
    let f = fixture(40).await;
    // 119 minutes closed this month: below the threshold of 120.
    let mut done = Call::start(id(2), USER, lesson_id(), datetime!(2026-12-02 10:00:00 UTC));
    done.ended_at = Some(datetime!(2026-12-02 12:00:00 UTC));
    done.duration_seconds = Some(119 * 60);
    f.calls.create(&done).await.unwrap();
    let below = f.service.start(USER, lesson_id()).await.unwrap().unwrap();
    assert_eq!(below.minutes_used_this_month, 119);
    assert!(!below.over_threshold);
    // One more minute reaches it.
    let mut more = Call::start(id(3), USER, lesson_id(), datetime!(2026-12-03 10:00:00 UTC));
    more.ended_at = Some(datetime!(2026-12-03 10:01:00 UTC));
    more.duration_seconds = Some(60);
    f.calls.create(&more).await.unwrap();
    let reached = f.service.start(USER, lesson_id()).await.unwrap().unwrap();
    assert_eq!(reached.minutes_used_this_month, 120);
    assert!(reached.over_threshold);
    assert_eq!(reached.monthly_threshold_minutes, THRESHOLD);
}

#[tokio::test]
async fn the_session_prompt_is_kept_for_the_owner_of_the_call() {
    let f = fixture(40).await;
    let started = f.service.start(USER, lesson_id()).await.unwrap().unwrap();
    let held = f.service.session_prompt(USER, started.call_id).unwrap();
    assert_eq!(held.language, domain::ContentLanguage::En);
    assert_eq!(held.lesson_id, lesson_id());
    let prompt = &held.system_prompt;
    assert!(prompt.contains(crate::prompts::TeacherPrompts::embedded().system.trim_end()));
    assert!(prompt.contains("[h1] heading"));
    assert!(prompt.contains("Borrowing basics"));
    let other = UserId::new(Uuid::from_u128(77));
    assert!(f.service.session_prompt(other, started.call_id).is_none());

    // A new call of the same user replaces it.
    let next = f.service.start(USER, lesson_id()).await.unwrap().unwrap();
    assert!(f.service.session_prompt(USER, started.call_id).is_none());
    assert!(f.service.session_prompt(USER, next.call_id).is_some());
}

#[tokio::test]
async fn a_closed_call_has_no_session_prompt() {
    let f = fixture(40).await;
    let ended = f.service.start(USER, lesson_id()).await.unwrap().unwrap();
    let other = UserId::new(Uuid::from_u128(77));
    f.service.end(other, ended.call_id).await.unwrap_err();
    assert!(f.service.session_prompt(USER, ended.call_id).is_some());
    f.service.end(USER, ended.call_id).await.unwrap();
    assert!(f.service.session_prompt(USER, ended.call_id).is_none());

    let stale = f.service.start(USER, lesson_id()).await.unwrap().unwrap();
    f.clock.set(f.clock.now() + crate::calls::STALE_AFTER);
    f.service.close_stale().await.unwrap();
    assert!(f.service.session_prompt(USER, stale.call_id).is_none());
}

/// A user who spent far more than any daily budget.
pub(crate) struct Spent;

#[async_trait::async_trait]
impl domain::LlmUsageRepository for Spent {
    async fn tokens_on(&self, _: UserId, _: time::Date) -> Result<u64, domain::RepositoryError> {
        Ok(1_000_000)
    }
    async fn add_tokens(
        &self,
        _: UserId,
        _: time::Date,
        _: u64,
    ) -> Result<(), domain::RepositoryError> {
        Ok(())
    }
}

#[tokio::test]
async fn a_spent_llm_budget_refuses_the_start_and_stores_no_call() {
    let users = MemUsers::with_owner();
    let cipher = Arc::new(FakeCipher);
    users.give_key(USER, &cipher, "sk-owner");
    let clock = Arc::new(TestClock::new(datetime!(2026-12-10 10:00:00 UTC)));
    let budget = crate::budget::LlmBudget::new(Arc::new(Spent), clock, 10);
    let keys = Arc::new(LlmKeys::new(users, cipher).with_budget(Arc::new(budget)));
    let f = fixture_with(40, keys).await;
    let before = open_count(&f).await;
    let err = f.service.start(USER, lesson_id()).await.unwrap_err();
    assert!(matches!(err, AppError::LlmBudgetExceeded { .. }), "{err:?}");
    assert_eq!(open_count(&f).await, before);
}

#[tokio::test]
async fn a_reached_tts_cap_offers_no_call_and_stores_none() {
    let f = fixture(40).await;
    let usage = &f.audio.usage;
    usage.add_chars(CHAR_MONTH, CHAR_CAP - 1).await.unwrap();
    assert!(f.service.availability(USER).await.unwrap().is_some());

    usage.add_chars(CHAR_MONTH, 1).await.unwrap();
    assert_eq!(f.service.availability(USER).await.unwrap(), None);
    assert_eq!(f.service.start(USER, lesson_id()).await.unwrap(), None);
    assert_eq!(open_count(&f).await, 1);
    // A call already open is still closed.
    f.service.end(USER, id(1)).await.unwrap();
}
