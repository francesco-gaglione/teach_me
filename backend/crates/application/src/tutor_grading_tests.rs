//! The `tutor_grading` job (`chat.md` §6.5, `jobs.md` §1): it is queued when a
//! session closes with answers still `pending`, grades them later through the
//! same functions as the chat turns, and voids what the Grader never answers.
//! In-memory repositories, a fake Grader model and the real job runner.

use std::sync::Arc;
use std::time::Duration;

use domain::{
    Job, JobErrorCode, JobKind, JobStatus, OpenedFrom, SlotKind, SlotStatus, TopicEventPayload,
    TutorSession, TutorSessionStatus,
};
use time::Duration as Span;

use crate::budget::LlmBudget;
use crate::exam_tools_tests::{Env, USER, done, env, forget_evidence, grade, late, topic_id};
use crate::fakes::{FakeCipher, MemUsers, SeqIds, Step};
use crate::jobs::JobSweep;
use crate::{
    JobRunner, JobService, JobSettings, LlmKeys, RunTutorGrading, TutorGradingSettings,
    TutorGradingSweep,
};
use domain::{LlmUsageRepository, RepositoryError, TutorSessionRepository};

const SLOW: Duration = Duration::from_millis(50);

/// A reply the Grader cannot use: it fails at once.
fn bad() -> Vec<Step> {
    vec![Step::Delta("not json")]
}

pub(crate) fn settings() -> TutorGradingSettings {
    TutorGradingSettings {
        attempts: 3,
        retry_delay: Duration::ZERO,
        grader_timeout: SLOW,
    }
}

fn no_key() -> Arc<LlmKeys> {
    Arc::new(LlmKeys::new(MemUsers::with_owner(), Arc::new(FakeCipher)))
}

/// A runner of the `tutor_grading` kind over the fixture's repositories, with
/// the keys the owner has (`keys`) for both the runner and the job.
fn runner_with(e: &Env, keys: Arc<LlmKeys>, grading: TutorGradingSettings) -> JobRunner {
    runner_split(e, keys.clone(), keys, grading)
}

/// Like [`runner_with`], with the keys the runner's gate sees and the keys the
/// handler sees apart: the handler's own check is what a key that goes away in
/// the middle of a run meets.
fn runner_split(
    e: &Env,
    gate_keys: Arc<LlmKeys>,
    keys: Arc<LlmKeys>,
    grading: TutorGradingSettings,
) -> JobRunner {
    let service = Arc::new(JobService::new(
        e.repo.clone(),
        e.repo.clone(),
        e.events.clone(),
        e.clock.clone(),
        Arc::new(SeqIds::default()),
        gate_keys,
    ));
    let handler = Arc::new(RunTutorGrading::new(
        e.repo.clone(),
        e.repo.clone(),
        e.grading.clone(),
        e.placement.clone(),
        e.sessions.clone(),
        keys,
        e.clock.clone(),
        grading,
    ));
    JobRunner::new(
        service,
        JobSettings {
            max_concurrent: 1,
            job_timeout: Duration::from_secs(30),
            max_attempts: 3,
            store_retry_delay: Duration::from_millis(1),
        },
    )
    .with_handler(JobKind::TutorGrading, handler)
}

pub(crate) fn runner(e: &Env) -> JobRunner {
    runner_with(e, crate::fakes::owner_keys(), settings())
}

pub(crate) fn grading_jobs(e: &Env) -> Vec<Job> {
    let s = e.repo.0.lock().unwrap();
    s.jobs
        .iter()
        .filter(|j| j.kind == JobKind::TutorGrading)
        .cloned()
        .collect()
}

/// A recheck session whose answer the Grader was late for: it is finished
/// with one `pending` slot.
async fn pending_recheck(e: &Env) -> TutorSession {
    let session = e.recheck().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    let result = done(
        e.grade(&session, answer, first["slot_id"].as_str().unwrap())
            .await
            .unwrap(),
    );
    assert_eq!(result["verdict"], "pending");
    session
}

/// A plain surprise session left open with one `pending` slot.
async fn pending_surprise(e: &Env) -> TutorSession {
    let session = e.surprise().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    e.grade(&session, answer, first["slot_id"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(e.slot().status, SlotStatus::Pending);
    session
}

fn session_updates(e: &Env, session: &TutorSession, pending: u32) -> usize {
    e.events
        .snapshot()
        .iter()
        .filter(|ev| {
            matches!(&ev.payload, TopicEventPayload::SessionUpdated(s)
                if s.id == session.id && s.result.as_ref().is_some_and(|r| r.pending_count == pending))
        })
        .count()
}

// ------------------------------------------------------------ enqueueing

#[tokio::test]
async fn a_session_that_finishes_with_a_pending_slot_queues_the_job() {
    let e = env(vec![late()], SLOW).await;
    pending_recheck(&e).await;
    let jobs = grading_jobs(&e);
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].status, JobStatus::Queued);
    assert_eq!(jobs[0].topic_id, topic_id());
}

#[tokio::test]
async fn an_abandoned_session_with_a_pending_slot_queues_the_job() {
    let e = env(vec![late()], SLOW).await;
    let session = pending_surprise(&e).await;
    assert!(grading_jobs(&e).is_empty(), "the session is still open");
    e.sessions
        .abandon(USER, topic_id(), session.id)
        .await
        .unwrap();
    assert_eq!(grading_jobs(&e).len(), 1);
}

#[tokio::test]
async fn a_replaced_session_with_a_pending_slot_queues_the_job() {
    let e = env(vec![late()], SLOW).await;
    let session = pending_surprise(&e).await;
    e.sessions
        .open(USER, topic_id(), OpenedFrom::Topic)
        .await
        .unwrap();
    assert_eq!(e.session(session.id).status, TutorSessionStatus::Finished);
    assert_eq!(grading_jobs(&e).len(), 1);
}

#[tokio::test]
async fn an_idle_session_with_a_pending_slot_queues_the_job_when_abandoned() {
    let e = env(vec![late()], SLOW).await;
    let session = pending_surprise(&e).await;
    e.advance(Span::hours(25));
    assert!(
        e.sessions
            .live_session(USER, topic_id())
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(e.session(session.id).status, TutorSessionStatus::Abandoned);
    assert_eq!(grading_jobs(&e).len(), 1);
}

#[tokio::test]
async fn a_session_with_nothing_pending_queues_no_job() {
    let e = env(vec![grade("correct")], SLOW).await;
    let session = e.surprise().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    e.grade(&session, answer, first["slot_id"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(e.slot().status, SlotStatus::Graded);
    e.sessions
        .abandon(USER, topic_id(), session.id)
        .await
        .unwrap();
    assert!(grading_jobs(&e).is_empty(), "a graded slot is done");

    // An unanswered open slot becomes void: nothing to grade either.
    let again = e.recheck().await;
    e.sessions
        .abandon(USER, topic_id(), again.id)
        .await
        .unwrap();
    assert_eq!(grading_jobs(&e).len(), 0);
}

// --------------------------------------------------------------- running

#[tokio::test]
async fn the_job_grades_a_pending_recheck_with_its_evidence_result_and_event() {
    let e = env(vec![late(), grade("incorrect")], SLOW).await;
    let session = pending_recheck(&e).await;
    assert_eq!(e.evidence_count(), 0);
    let before = e.events.snapshot().len();

    assert!(runner(&e).run_next().await.unwrap());
    let job = grading_jobs(&e).remove(0);
    assert_eq!(job.status, JobStatus::Succeeded);
    assert_eq!(e.slot().status, SlotStatus::Graded);
    assert_eq!(e.evidence_count(), 1);
    let stored = e.session(session.id);
    assert_eq!(stored.status, TutorSessionStatus::Finished);
    let result = stored.result.unwrap();
    assert_eq!((result.pending_count, result.level_changes.len()), (0, 1));
    assert!(e.level_of("s0") < 3);
    assert_eq!(session_updates(&e, &session, 0), 1);
    assert!(e.events.snapshot().len() > before);
}

#[tokio::test]
async fn a_slot_the_grader_never_answers_becomes_void_after_the_attempts() {
    let e = env(vec![late(), bad(), bad(), bad()], SLOW).await;
    let session = pending_recheck(&e).await;
    assert_eq!(session_updates(&e, &session, 1), 1);

    assert!(runner(&e).run_next().await.unwrap());
    assert_eq!(grading_jobs(&e)[0].status, JobStatus::Succeeded);
    // The turn's try and three attempts of the job, no more.
    assert_eq!(e.requests().len(), 4);
    assert_eq!(e.slot().status, SlotStatus::Void);
    assert_eq!(e.evidence_count(), 0);
    assert_eq!(e.level_of("s0"), 3);
    let result = e.session(session.id).result.unwrap();
    assert_eq!((result.pending_count, result.level_changes.len()), (0, 0));
    assert_eq!(session_updates(&e, &session, 0), 1);
}

#[tokio::test]
async fn a_late_answer_within_the_attempts_is_graded_not_voided() {
    let e = env(vec![late(), bad(), grade("correct")], SLOW).await;
    pending_recheck(&e).await;
    assert!(runner(&e).run_next().await.unwrap());
    assert_eq!(e.slot().status, SlotStatus::Graded);
    assert_eq!(e.requests().len(), 3);
    assert_eq!(e.evidence_count(), 1);
}

#[tokio::test]
async fn a_missing_key_fails_the_job_without_counting_an_attempt() {
    let e = env(vec![late(), grade("incorrect")], SLOW).await;
    pending_recheck(&e).await;
    let before = e.slot().retry_count;

    let blind = runner_with(&e, no_key(), settings());
    assert!(blind.run_next().await.unwrap());
    let job = grading_jobs(&e).remove(0);
    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(job.error.unwrap().code, JobErrorCode::LlmKeyMissing);
    let slot = e.slot();
    assert_eq!(
        (slot.status, slot.retry_count),
        (SlotStatus::Pending, before)
    );
    assert_eq!(e.requests().len(), 1, "the Grader was not asked");

    // The owner enters the key and retries the job: the slot is graded.
    e.jobs.retry(USER, topic_id(), job.id).await.unwrap();
    let sighted = JobRunner::new(
        e.jobs.clone(),
        JobSettings {
            max_concurrent: 1,
            job_timeout: Duration::from_secs(30),
            max_attempts: 3,
            store_retry_delay: Duration::from_millis(1),
        },
    )
    .with_handler(
        JobKind::TutorGrading,
        Arc::new(RunTutorGrading::new(
            e.repo.clone(),
            e.repo.clone(),
            e.grading.clone(),
            e.placement.clone(),
            e.sessions.clone(),
            crate::fakes::owner_keys(),
            e.clock.clone(),
            settings(),
        )),
    );
    assert!(sighted.run_next().await.unwrap());
    assert_eq!(grading_jobs(&e)[0].status, JobStatus::Succeeded);
    assert_eq!(e.slot().status, SlotStatus::Graded);
}

#[tokio::test]
async fn one_job_settles_every_closed_session_of_the_topic() {
    let e = env(
        vec![late(), late(), grade("incorrect"), grade("correct")],
        SLOW,
    )
    .await;
    let first = pending_recheck(&e).await;
    e.advance(Span::minutes(5));
    let second = pending_recheck(&e).await;
    assert_ne!(first.id, second.id);
    assert_eq!(
        grading_jobs(&e).len(),
        1,
        "queued once, whatever the closes"
    );

    assert!(runner(&e).run_next().await.unwrap());
    assert!(!runner(&e).run_next().await.unwrap(), "nothing else queued");
    for s in [&first, &second] {
        assert_eq!(e.session(s.id).result.unwrap().pending_count, 0);
    }
    assert!(
        e.repo
            .0
            .lock()
            .unwrap()
            .tutor_slots
            .iter()
            .all(|(_, s)| s.status == SlotStatus::Graded)
    );
}

#[tokio::test]
async fn the_job_survives_a_restart_and_a_second_run_changes_nothing() {
    let e = env(vec![late(), grade("incorrect")], SLOW).await;
    pending_recheck(&e).await;

    // The backend stopped while the job ran: it is queued again at startup.
    let mut running = grading_jobs(&e).remove(0);
    let now = *e.clock.0.lock().unwrap();
    running.start(now).unwrap();
    {
        let mut s = e.repo.0.lock().unwrap();
        let row = s.jobs.iter_mut().find(|j| j.id == running.id).unwrap();
        *row = running;
    }
    let recovery = e.jobs.recover_interrupted(3).await.unwrap();
    assert_eq!((recovery.requeued, recovery.failed), (1, 0));
    assert!(runner(&e).run_next().await.unwrap());
    assert_eq!(grading_jobs(&e)[0].status, JobStatus::Succeeded);
    assert_eq!((e.requests().len(), e.evidence_count()), (2, 1));
    let events = e.events.snapshot().len();

    // Run again for the same work (a duplicate job): nothing is asked or written.
    e.jobs
        .enqueue_pending(topic_id(), JobKind::TutorGrading)
        .await
        .unwrap()
        .unwrap();
    assert!(runner(&e).run_next().await.unwrap());
    assert_eq!((e.requests().len(), e.evidence_count()), (2, 1));
    let updates = e.events.snapshot()[events..]
        .iter()
        .filter(|ev| matches!(ev.payload, TopicEventPayload::SessionUpdated(_)))
        .count();
    assert_eq!(updates, 0);
}

#[tokio::test]
async fn the_job_writes_the_evidence_a_graded_slot_lost() {
    let e = env(vec![grade("incorrect")], SLOW).await;
    let session = e.recheck().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    e.grade(&session, answer, first["slot_id"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(e.evidence_count(), 1);
    // A crash between the verdict and the evidence.
    forget_evidence(&e);
    assert_eq!(e.evidence_count(), 0);
    assert!(grading_jobs(&e).is_empty(), "nothing was pending");

    e.jobs
        .enqueue_pending(topic_id(), JobKind::TutorGrading)
        .await
        .unwrap()
        .unwrap();
    assert!(runner(&e).run_next().await.unwrap());
    assert_eq!(e.evidence_count(), 1);
    assert_eq!(e.requests().len(), 1, "no grading, only the evidence");
}

#[tokio::test]
async fn an_old_session_is_not_visited_for_its_evidence() {
    let e = env(vec![grade("incorrect")], SLOW).await;
    let session = e.recheck().await;
    let (first, answer) = e.ask_and_answer(&session).await;
    e.grade(&session, answer, first["slot_id"].as_str().unwrap())
        .await
        .unwrap();
    forget_evidence(&e);
    e.advance(Span::days(3));
    e.jobs
        .enqueue_pending(topic_id(), JobKind::TutorGrading)
        .await
        .unwrap()
        .unwrap();
    assert!(runner(&e).run_next().await.unwrap());
    assert_eq!(e.evidence_count(), 0);
}

#[tokio::test]
async fn a_pending_slot_with_no_skill_is_left_alone_and_the_job_ends() {
    let e = env(vec![], SLOW).await;
    let session = e.surprise().await;
    let (_, answer) = e.ask_and_answer(&session).await;
    {
        let mut s = e.repo.0.lock().unwrap();
        let slot = &mut s.tutor_slots[0].1;
        slot.plan.kind = SlotKind::Integrated;
        slot.plan.skill_key = None;
        slot.status = SlotStatus::Pending;
        slot.answer_message_id = Some(answer);
    }
    e.sessions
        .abandon(USER, topic_id(), session.id)
        .await
        .unwrap();
    assert!(
        grading_jobs(&e).is_empty(),
        "nothing the job could grade: no job is queued for it"
    );
    e.jobs
        .enqueue_pending(topic_id(), JobKind::TutorGrading)
        .await
        .unwrap()
        .unwrap();
    assert!(runner(&e).run_next().await.unwrap());
    assert_eq!(grading_jobs(&e)[0].status, JobStatus::Succeeded);
    assert_eq!(e.slot().status, SlotStatus::Pending, "issue #40");
    assert_eq!(e.requests().len(), 0);
}

/// A second `pending` slot in the closed session of `pending_recheck`, answered
/// by a message of its own, as a session with several questions would have.
async fn add_pending_slot(e: &Env, session: &TutorSession) {
    let answer = e.say(session, "Un'altra risposta.").await;
    let mut slot = e.slot();
    slot.id = domain::SlotId::new(uuid::Uuid::from_u128(0x5107));
    slot.position = 1;
    slot.answer_message_id = Some(answer);
    e.repo.0.lock().unwrap().tutor_slots.push((USER, slot));
}

#[tokio::test]
async fn a_slot_that_hangs_does_not_cost_the_others_their_attempts() {
    // The first slot is late three times; the second answers at its first try.
    let e = env(vec![late(), late(), late(), late(), grade("correct")], SLOW).await;
    let session = pending_recheck(&e).await;
    add_pending_slot(&e, &session).await;

    assert!(runner(&e).run_next().await.unwrap());
    assert_eq!(grading_jobs(&e)[0].status, JobStatus::Succeeded);
    let slots = e.repo.0.lock().unwrap().tutor_slots.clone();
    assert_eq!(slots[0].1.status, SlotStatus::Void);
    assert_eq!(slots[1].1.status, SlotStatus::Graded);
    assert_eq!(e.evidence_count(), 1);
    assert_eq!(e.session(session.id).result.unwrap().pending_count, 0);
}

#[tokio::test]
async fn a_rejected_key_or_spent_credit_ends_the_job_without_counting_an_attempt() {
    for (fail, code) in [
        (
            domain::ChatErrorCode::LlmKeyRejected,
            JobErrorCode::LlmKeyRejected,
        ),
        (
            domain::ChatErrorCode::LlmCreditExhausted,
            JobErrorCode::LlmCreditExhausted,
        ),
    ] {
        let e = env(vec![late(), vec![Step::Fail(fail)]], SLOW).await;
        pending_recheck(&e).await;
        let before = e.slot().retry_count;

        assert!(runner(&e).run_next().await.unwrap());
        let job = grading_jobs(&e).remove(0);
        assert_eq!(job.status, JobStatus::Failed, "{code:?}");
        assert_eq!(job.error.unwrap().code, code);
        let slot = e.slot();
        assert_eq!(
            (slot.status, slot.retry_count),
            (SlotStatus::Pending, before)
        );
        assert_eq!(e.requests().len(), 2, "asked once, not three times");
    }
}

#[tokio::test]
async fn a_key_that_goes_away_during_the_run_fails_the_job_and_asks_nothing() {
    let e = env(vec![late(), grade("incorrect")], SLOW).await;
    pending_recheck(&e).await;
    // The runner's gate sees a key; the handler's own check does not.
    let runner = runner_split(&e, crate::fakes::owner_keys(), no_key(), settings());
    assert!(runner.run_next().await.unwrap());
    let job = grading_jobs(&e).remove(0);
    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(job.error.unwrap().code, JobErrorCode::LlmKeyMissing);
    assert_eq!(e.slot().status, SlotStatus::Pending);
    assert_eq!(e.requests().len(), 1);
}

#[tokio::test]
async fn a_pending_slot_whose_answer_is_gone_is_voided_without_asking() {
    let e = env(vec![late()], SLOW).await;
    let session = pending_recheck(&e).await;
    e.repo.0.lock().unwrap().tutor_slots[0].1.answer_message_id =
        Some(crate::exam_tools_tests::next_message_id());
    assert!(runner(&e).run_next().await.unwrap());
    assert_eq!(e.slot().status, SlotStatus::Void);
    assert_eq!(e.requests().len(), 1);
    assert_eq!(e.session(session.id).result.unwrap().pending_count, 0);
}

// ----------------------------------------------------------------- fixes

/// What the owner spent today is over any limit.
struct Spent;

#[async_trait::async_trait]
impl LlmUsageRepository for Spent {
    async fn tokens_on(&self, _: domain::UserId, _: time::Date) -> Result<u64, RepositoryError> {
        Ok(1_000_000)
    }
    async fn add_tokens(
        &self,
        _: domain::UserId,
        _: time::Date,
        _: u64,
    ) -> Result<(), RepositoryError> {
        Ok(())
    }
}

fn sweeper(e: &Env) -> Arc<TutorGradingSweep> {
    Arc::new(TutorGradingSweep::new(e.repo.clone(), e.jobs.clone()))
}

#[tokio::test]
async fn the_sweep_queues_a_job_for_slots_no_job_was_queued_for() {
    let e = env(vec![late(), grade("incorrect")], SLOW).await;
    pending_recheck(&e).await;
    // The enqueue was lost: it failed, or the backend stopped after the close.
    e.repo.0.lock().unwrap().jobs.clear();
    assert_eq!(grading_jobs(&e).len(), 0);

    let runner = runner(&e).with_sweep(sweeper(&e));
    runner.sweep().await;
    assert_eq!(grading_jobs(&e).len(), 1);
    assert_eq!(grading_jobs(&e)[0].status, JobStatus::Queued);
    runner.sweep().await;
    assert_eq!(grading_jobs(&e).len(), 1, "an active job picks the work up");

    assert!(runner.run_next().await.unwrap());
    assert_eq!(e.slot().status, SlotStatus::Graded);
    runner.sweep().await;
    assert_eq!(grading_jobs(&e).len(), 1, "nothing is stranded any more");
}

#[tokio::test]
async fn the_sweep_leaves_a_failed_job_to_the_owner_to_retry() {
    let e = env(vec![late(), grade("incorrect")], SLOW).await;
    pending_recheck(&e).await;
    let blind = runner_with(&e, no_key(), settings()).with_sweep(sweeper(&e));
    assert!(blind.run_next().await.unwrap());
    assert_eq!(grading_jobs(&e)[0].status, JobStatus::Failed);

    blind.sweep().await;
    blind.sweep().await;
    assert_eq!(grading_jobs(&e).len(), 1, "no job per sweep, failing again");
}

#[tokio::test]
async fn the_sweep_queues_again_after_a_job_that_timed_out() {
    let e = env(vec![late(), grade("incorrect")], SLOW).await;
    pending_recheck(&e).await;
    let blind = runner_with(&e, no_key(), settings()).with_sweep(sweeper(&e));
    assert!(blind.run_next().await.unwrap());
    // The owner cannot fix a timeout: the sweep takes it up again.
    for j in &mut e.repo.0.lock().unwrap().jobs {
        if let Some(err) = j.error.as_mut() {
            err.code = JobErrorCode::Timeout;
        }
    }
    blind.sweep().await;
    let jobs = grading_jobs(&e);
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[1].status, JobStatus::Queued);
}

#[tokio::test]
async fn the_sweep_ignores_open_sessions_and_slots_with_no_skill() {
    let e = env(vec![late()], SLOW).await;
    pending_surprise(&e).await;
    e.repo.0.lock().unwrap().jobs.clear();
    sweeper(&e).sweep().await;
    assert!(grading_jobs(&e).is_empty(), "its own turns retry it");

    let session = e.session(e.slot().session_id);
    e.repo.0.lock().unwrap().tutor_slots[0].1.plan.skill_key = None;
    e.sessions
        .abandon(USER, topic_id(), session.id)
        .await
        .unwrap();
    sweeper(&e).sweep().await;
    assert!(grading_jobs(&e).is_empty(), "issue #40");
}

#[tokio::test]
async fn the_job_repairs_a_session_whose_slot_was_voided_before_its_hooks_ran() {
    let e = env(vec![late()], SLOW).await;
    let session = pending_recheck(&e).await;
    // A crash after the voiding was stored, before the result followed.
    let mut slot = e.slot();
    slot.void().unwrap();
    e.repo.update_slot(USER, &slot).await.unwrap();
    assert_eq!(e.session(session.id).result.unwrap().pending_count, 1);

    assert!(runner(&e).run_next().await.unwrap());
    assert_eq!(grading_jobs(&e)[0].status, JobStatus::Succeeded);
    assert_eq!(e.session(session.id).result.unwrap().pending_count, 0);
    assert_eq!(session_updates(&e, &session, 0), 1);
    assert_eq!(e.requests().len(), 1, "nothing was asked");
}

#[tokio::test]
async fn a_budget_spent_during_the_run_does_not_stop_the_job() {
    let e = env(vec![late(), grade("incorrect")], SLOW).await;
    pending_recheck(&e).await;
    // The runner's gate (the start) sees budget; the handler's keys do not.
    let users = MemUsers::with_owner();
    let cipher = Arc::new(FakeCipher);
    users.give_key(domain::UserId::OWNER, &cipher, "sk-owner");
    let spent = Arc::new(
        LlmKeys::new(users, cipher).with_budget(Arc::new(LlmBudget::new(
            Arc::new(Spent),
            e.clock.clone(),
            10,
        ))),
    );
    let runner = runner_split(&e, crate::fakes::owner_keys(), spent, settings());
    assert!(runner.run_next().await.unwrap());
    assert_eq!(grading_jobs(&e)[0].status, JobStatus::Succeeded);
    assert_eq!(e.slot().status, SlotStatus::Graded);
}

#[tokio::test]
async fn an_answer_too_long_to_send_is_voided_at_once() {
    let e = env(vec![late()], SLOW).await;
    let session = pending_recheck(&e).await;
    let answer = e.slot().answer_message_id.unwrap();
    {
        let mut s = e.repo.0.lock().unwrap();
        let message = s.messages.iter_mut().find(|m| m.id == answer).unwrap();
        message.parts = vec![domain::MessagePart::Text(
            "x".repeat(domain::chat::MESSAGE_TEXT_MAX_CHARS + 1),
        )];
    }
    // A retry that slept between attempts would not end within the time.
    let slow = TutorGradingSettings {
        retry_delay: Duration::from_secs(3600),
        ..settings()
    };
    let runner = runner_with(&e, crate::fakes::owner_keys(), slow);
    let run = runner.run_next();
    assert!(
        tokio::time::timeout(Duration::from_secs(5), run)
            .await
            .unwrap()
            .unwrap()
    );
    assert_eq!(e.slot().status, SlotStatus::Void);
    assert_eq!(e.slot().retry_count, 0);
    assert_eq!(e.requests().len(), 1, "the Grader was not asked");
    assert_eq!(e.session(session.id).result.unwrap().pending_count, 0);
}
