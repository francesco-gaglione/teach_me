//! Ending a call: the duration source, the cap, idempotence, isolation.

use std::sync::Arc;

use domain::{Call, CallId, CallRepository, ConversationDuration, LessonId, UserId};
use time::macros::datetime;
use uuid::Uuid;

use crate::calls::CallService;
use crate::error::AppError;
use crate::fakes::{FakeConversations, MemCalls, TestClock};
use domain::Clock;

const USER: UserId = UserId::OWNER;
const THRESHOLD: u32 = 120;

struct Fixture {
    service: CallService,
    calls: Arc<MemCalls>,
    conversations: Arc<FakeConversations>,
    clock: Arc<TestClock>,
}

fn id(n: u128) -> CallId {
    CallId::new(Uuid::from_u128(n))
}

/// A call that started at 10:00; the clock reads `minutes` later.
async fn fixture(answer: Result<ConversationDuration, String>, minutes: i64) -> Fixture {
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
    let conversations = FakeConversations::answering(answer);
    let clock = Arc::new(TestClock::new(start + time::Duration::minutes(minutes)));
    Fixture {
        service: CallService::new(
            calls.clone(),
            conversations.clone(),
            clock.clone(),
            THRESHOLD,
        ),
        calls,
        conversations,
        clock,
    }
}

#[tokio::test]
async fn the_duration_of_the_service_is_stored_as_read_without_a_cap() {
    let f = fixture(Ok(ConversationDuration::Ended(2000)), 40).await;
    let ended = f.service.end(USER, id(1), Some("conv_1")).await.unwrap();
    assert_eq!(ended.duration_seconds, 2000);
    assert_eq!(ended.minutes_used_this_month, 34);
    assert_eq!(ended.monthly_threshold_minutes, THRESHOLD);
    assert!(!ended.over_threshold);
    let stored = f.calls.get(USER, id(1)).await.unwrap().unwrap();
    assert_eq!(stored.duration_seconds, Some(2000));
    assert_eq!(stored.conversation_id.as_deref(), Some("conv_1"));
    assert_eq!(f.conversations.request_count(), 1);
}

#[tokio::test]
async fn without_a_conversation_id_the_wall_clock_is_used_and_capped() {
    let f = fixture(Ok(ConversationDuration::Ended(5)), 45).await;
    let ended = f.service.end(USER, id(1), None).await.unwrap();
    assert_eq!(ended.duration_seconds, 1800);
    assert_eq!(f.conversations.request_count(), 0);
}

#[tokio::test]
async fn a_short_call_without_an_id_keeps_its_wall_clock_time() {
    let f = fixture(Ok(ConversationDuration::Ended(5)), 3).await;
    let ended = f.service.end(USER, id(1), None).await.unwrap();
    assert_eq!(ended.duration_seconds, 180);
    assert_eq!(ended.minutes_used_this_month, 3);
}

#[tokio::test]
async fn a_clock_that_went_back_never_stores_a_negative_duration() {
    let f = fixture(Ok(ConversationDuration::NotFound), -5).await;
    let ended = f.service.end(USER, id(1), None).await.unwrap();
    assert_eq!(ended.duration_seconds, 0);
}

#[tokio::test]
async fn a_service_error_or_an_unknown_conversation_falls_back_to_the_wall_clock() {
    for answer in [Err("down".to_owned()), Ok(ConversationDuration::NotFound)] {
        let f = fixture(answer, 10).await;
        let ended = f.service.end(USER, id(1), Some("conv_1")).await.unwrap();
        assert_eq!(ended.duration_seconds, 600);
        assert_eq!(f.conversations.request_count(), 1);
    }
}

#[tokio::test]
async fn a_repeated_end_returns_the_stored_values_and_asks_nobody() {
    let f = fixture(Ok(ConversationDuration::Ended(734)), 15).await;
    let first = f.service.end(USER, id(1), Some("conv_1")).await.unwrap();
    f.clock.set(datetime!(2026-12-10 11:00:00 UTC));
    *f.conversations.answer.lock().unwrap() = Ok(ConversationDuration::Ended(1));
    let second = f.service.end(USER, id(1), Some("other")).await.unwrap();
    assert_eq!(first, second);
    assert_eq!(second.minutes_used_this_month, 13);
    assert_eq!(f.conversations.request_count(), 1);
    let stored = f.calls.get(USER, id(1)).await.unwrap().unwrap();
    assert_eq!(stored.conversation_id.as_deref(), Some("conv_1"));
}

#[tokio::test]
async fn a_lost_race_answers_with_what_the_winner_stored() {
    let f = fixture(Ok(ConversationDuration::Ended(900)), 20).await;
    *f.calls.race.lock().unwrap() = Some(120);
    let ended = f.service.end(USER, id(1), Some("conv_1")).await.unwrap();
    assert_eq!(ended.duration_seconds, 120);
    assert_eq!(ended.minutes_used_this_month, 2);
}

#[tokio::test]
async fn reaching_the_threshold_flags_it() {
    let f = fixture(Ok(ConversationDuration::Ended(7200)), 20).await;
    let ended = f.service.end(USER, id(1), Some("conv_1")).await.unwrap();
    assert_eq!(ended.minutes_used_this_month, 120);
    assert!(ended.over_threshold);
}

#[tokio::test]
async fn a_call_of_another_user_or_a_missing_one_is_not_found() {
    let f = fixture(Ok(ConversationDuration::Ended(10)), 1).await;
    let other = UserId::new(Uuid::from_u128(77));
    for (user, call) in [(other, id(1)), (USER, id(2))] {
        let err = f.service.end(user, call, Some("c")).await.unwrap_err();
        assert!(matches!(err, AppError::NotFound), "{err:?}");
    }
    assert_eq!(f.conversations.request_count(), 0);
    assert!(f.calls.get(USER, id(1)).await.unwrap().unwrap().is_open());
}

/// Seeds a second open call, started at 10:00, with the given conversation id.
async fn seed(f: &Fixture, n: u128, conversation: Option<&str>) {
    let mut call = Call::start(
        id(n),
        USER,
        LessonId::new(Uuid::from_u128(9)),
        datetime!(2026-12-10 10:00:00 UTC),
    );
    call.conversation_id = conversation.map(str::to_owned);
    f.calls.create(&call).await.unwrap();
}

async fn stored(f: &Fixture, n: u128) -> Call {
    f.calls.get(USER, id(n)).await.unwrap().unwrap()
}

#[tokio::test]
async fn a_stale_call_with_an_id_takes_the_duration_as_read() {
    let f = fixture(Ok(ConversationDuration::Ended(2000)), 40).await;
    f.calls.calls.lock().unwrap()[0].conversation_id = Some("conv_1".into());
    assert_eq!(f.service.close_stale().await.unwrap(), 1);
    let call = stored(&f, 1).await;
    assert_eq!(call.duration_seconds, Some(2000));
    assert_eq!(call.conversation_id.as_deref(), Some("conv_1"));
    assert_eq!(call.ended_at, Some(f.clock.now()));
    assert_eq!(f.conversations.request_count(), 1);
}

#[tokio::test]
async fn a_stale_call_the_service_does_not_know_is_closed_with_zero() {
    let f = fixture(Ok(ConversationDuration::NotFound), 40).await;
    f.calls.calls.lock().unwrap()[0].conversation_id = Some("conv_1".into());
    f.service.close_stale().await.unwrap();
    assert_eq!(stored(&f, 1).await.duration_seconds, Some(0));
}

#[tokio::test]
async fn a_stale_call_the_service_cannot_read_is_closed_at_the_limit() {
    let f = fixture(Err("down".to_owned()), 40).await;
    f.calls.calls.lock().unwrap()[0].conversation_id = Some("conv_1".into());
    f.service.close_stale().await.unwrap();
    assert_eq!(stored(&f, 1).await.duration_seconds, Some(1800));
}

#[tokio::test]
async fn a_stale_call_without_an_id_is_closed_at_the_limit_without_a_request() {
    let f = fixture(Ok(ConversationDuration::Ended(5)), 40).await;
    f.service.close_stale().await.unwrap();
    assert_eq!(stored(&f, 1).await.duration_seconds, Some(1800));
    assert_eq!(f.conversations.request_count(), 0);
}

#[tokio::test]
async fn a_call_open_for_less_than_the_margin_is_left_alone() {
    let f = fixture(Ok(ConversationDuration::Ended(5)), 34).await;
    assert_eq!(f.service.close_stale().await.unwrap(), 0);
    assert!(stored(&f, 1).await.is_open());
    assert_eq!(f.conversations.request_count(), 0);
}

#[tokio::test]
async fn a_closed_call_is_left_alone() {
    let f = fixture(Ok(ConversationDuration::Ended(300)), 20).await;
    f.service.end(USER, id(1), Some("conv_1")).await.unwrap();
    f.clock.set(datetime!(2026-12-10 12:00:00 UTC));
    assert_eq!(f.service.close_stale().await.unwrap(), 0);
    assert_eq!(stored(&f, 1).await.duration_seconds, Some(300));
}

#[tokio::test]
async fn the_minutes_of_the_month_include_the_calls_closed_by_the_pass() {
    let f = fixture(Ok(ConversationDuration::Ended(2000)), 40).await;
    seed(&f, 2, Some("conv_2")).await;
    seed(&f, 3, None).await;
    assert_eq!(f.service.close_stale().await.unwrap(), 3);
    // 1800 + 2000 + 1800 seconds (calls 1 and 3 have no id), rounded up.
    let ended = f.service.end(USER, id(3), None).await.unwrap();
    assert_eq!(ended.minutes_used_this_month, 94);
}

#[tokio::test]
async fn an_end_after_the_pass_answers_with_the_stored_values() {
    let f = fixture(Ok(ConversationDuration::Ended(2000)), 40).await;
    f.calls.calls.lock().unwrap()[0].conversation_id = Some("conv_1".into());
    f.service.close_stale().await.unwrap();
    let ended = f.service.end(USER, id(1), Some("other")).await.unwrap();
    assert_eq!(ended.duration_seconds, 2000);
    assert_eq!(ended.minutes_used_this_month, 34);
    assert_eq!(f.conversations.request_count(), 1);
}
