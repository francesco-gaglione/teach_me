//! The `assessment_preparation` job (`chat.md` §6.1-6.2, `jobs.md` §2): a
//! final assessment in chat starts `preparing`, the job writes the integrated
//! problem and its rubric onto the session's slot and activates it. In-memory
//! repositories, a scripted model and the real job runner.

use std::sync::Arc;
use std::time::Duration;

use domain::{
    AssessmentKind, Job, JobErrorCode, JobKind, JobStatus, TopicEventPayload, TutorSession,
    TutorSessionRepository, TutorSessionStatus,
};

use crate::exam_tools_tests::{Env, USER, env, topic_id};
use crate::fakes::{FakeLlm, SeqIds, Step};
use crate::{
    AppError, AssessmentPreparer, JobRunner, JobService, JobSettings, RunAssessmentPreparation,
    prompts,
};

const GOOD: &str = r#"{"prepared_text": "A shop keeps its prices in a list and a loop changes them while reading them: deliver a corrected version and say what you changed.", "rubric_points": ["Finds that the list changes while it is read", "Delivers a version that does not change it while reading"]}"#;
const ONE_POINT: &str = r#"{"prepared_text": "A problem.", "rubric_points": ["Only one point"]}"#;
const SEVEN_POINTS: &str =
    r#"{"prepared_text": "A problem.", "rubric_points": ["a","b","c","d","e","f","g"]}"#;
const EMPTY_TEXT: &str =
    r#"{"prepared_text": "  ", "rubric_points": ["first point", "second point"]}"#;

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

fn long_point() -> &'static str {
    leak(format!(
        r#"{{"prepared_text": "A problem.", "rubric_points": ["fine", "{}"]}}"#,
        "x".repeat(201)
    ))
}

/// The fixture with a runner whose model answers with `replies`, in order.
fn runner(e: &Env, replies: Vec<&'static str>) -> (JobRunner, Arc<FakeLlm>) {
    let llm = FakeLlm::with(replies.into_iter().map(|r| vec![Step::Delta(r)]).collect());
    let service = Arc::new(JobService::new(
        e.repo.clone(),
        e.repo.clone(),
        e.events.clone(),
        e.clock.clone(),
        Arc::new(SeqIds::default()),
        crate::fakes::owner_keys(),
    ));
    let handler = Arc::new(RunAssessmentPreparation::new(
        e.repo.clone(),
        e.repo.clone(),
        e.repo.clone(),
        e.repo.clone(),
        e.repo.clone(),
        e.sessions.clone(),
        AssessmentPreparer::new(llm.clone(), prompts::assessment_preparation_prompts()),
    ));
    let runner = JobRunner::new(
        service,
        JobSettings {
            max_concurrent: 1,
            job_timeout: Duration::from_secs(30),
            max_attempts: 3,
            store_retry_delay: Duration::from_millis(1),
        },
    )
    .with_handler(JobKind::AssessmentPreparation, handler);
    (runner, llm)
}

fn jobs(e: &Env) -> Vec<Job> {
    let s = e.repo.0.lock().unwrap();
    s.jobs
        .iter()
        .filter(|j| j.kind == JobKind::AssessmentPreparation)
        .cloned()
        .collect()
}

fn slots(e: &Env) -> Vec<domain::Slot> {
    e.repo
        .0
        .lock()
        .unwrap()
        .tutor_slots
        .iter()
        .map(|(_, s)| s.clone())
        .collect()
}

async fn start(e: &Env) -> TutorSession {
    e.sessions
        .start_final_assessment(USER, topic_id())
        .await
        .unwrap()
}

#[tokio::test]
async fn a_final_assessment_starts_preparing_with_its_job_queued() {
    let e = env(vec![], Duration::from_millis(50)).await;
    let session = start(&e).await;
    assert_eq!(session.status, TutorSessionStatus::Preparing);
    assert_eq!(session.assessment_kind, Some(AssessmentKind::Final));
    assert!(session.branch_key.is_none());
    let jobs = jobs(&e);
    assert_eq!(jobs.len(), 1);
    assert_eq!(session.preparation_job_id, Some(jobs[0].id));
    assert_eq!(jobs[0].status, JobStatus::Queued);
    assert!(slots(&e).is_empty(), "the slot comes with the job");
}

#[tokio::test]
async fn the_job_stores_the_problem_and_activates_the_session() {
    let e = env(vec![], Duration::from_millis(50)).await;
    let session = start(&e).await;
    let (runner, llm) = runner(&e, vec![GOOD]);
    assert!(runner.run_next().await.unwrap());

    let job = &jobs(&e)[0];
    assert_eq!(job.status, JobStatus::Succeeded);
    assert_eq!(job.result, Some(domain::JobResult::Empty));
    assert_eq!(e.session(session.id).status, TutorSessionStatus::Active);
    assert_eq!(e.session(session.id).preparation_job_id, Some(job.id));
    // The integrated slot is made on its turn, not now (`chat.md` §6.2).
    assert_eq!(slots(&e).len(), 0);
    let problem = e
        .repo
        .integrated_problem(USER, session.id)
        .await
        .unwrap()
        .unwrap();
    assert!(problem.text.starts_with("A shop"));
    assert_eq!(problem.points.len(), 2);
    assert_eq!(llm.requests.lock().unwrap().len(), 1);
    assert!(e.events.snapshot().iter().any(|ev| matches!(
        &ev.payload,
        TopicEventPayload::SessionUpdated(s)
            if s.id == session.id && s.status == TutorSessionStatus::Active
    )));
}

#[tokio::test]
async fn the_context_lists_the_active_skills_and_says_none_for_no_lessons() {
    let e = env(vec![], Duration::from_millis(50)).await;
    start(&e).await;
    let (runner, llm) = runner(&e, vec![GOOD]);
    runner.run_next().await.unwrap();
    let requests = llm.requests.lock().unwrap();
    let context = &requests[0].system[1].text;
    assert!(
        context.contains("- [s0] (Rust) what s0 is about"),
        "{context}"
    );
    assert!(context.contains("None."), "{context}");
}

async fn fails_with_invalid_output(first: &'static str, second: &'static str) {
    let e = env(vec![], Duration::from_millis(50)).await;
    let session = start(&e).await;
    let (runner, llm) = runner(&e, vec![first, second]);
    assert!(runner.run_next().await.unwrap());

    let job = &jobs(&e)[0];
    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(
        job.error.as_ref().unwrap().code,
        JobErrorCode::InvalidOutput
    );
    assert_eq!(
        llm.requests.lock().unwrap().len(),
        2,
        "one call, one repair"
    );
    assert_eq!(e.session(session.id).status, TutorSessionStatus::Preparing);
    assert_eq!(slots(&e).len(), 0);
}

#[tokio::test]
async fn too_few_rubric_points_fail_the_job_and_leave_the_session_preparing() {
    fails_with_invalid_output(ONE_POINT, ONE_POINT).await;
}

#[tokio::test]
async fn too_many_rubric_points_fail_the_job() {
    fails_with_invalid_output(SEVEN_POINTS, SEVEN_POINTS).await;
}

#[tokio::test]
async fn a_rubric_point_over_200_characters_fails_the_job() {
    fails_with_invalid_output(long_point(), long_point()).await;
}

#[tokio::test]
async fn an_empty_problem_text_fails_the_job() {
    fails_with_invalid_output(EMPTY_TEXT, EMPTY_TEXT).await;
}

#[tokio::test]
async fn the_one_repair_can_save_the_job() {
    let e = env(vec![], Duration::from_millis(50)).await;
    let session = start(&e).await;
    let (runner, llm) = runner(&e, vec![ONE_POINT, GOOD]);
    runner.run_next().await.unwrap();
    assert_eq!(jobs(&e)[0].status, JobStatus::Succeeded);
    assert_eq!(e.session(session.id).status, TutorSessionStatus::Active);
    assert_eq!(llm.requests.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn retrying_a_failed_job_prepares_the_session() {
    let e = env(vec![], Duration::from_millis(50)).await;
    let session = start(&e).await;
    let (runner, _) = runner(&e, vec![ONE_POINT, ONE_POINT, GOOD]);
    runner.run_next().await.unwrap();
    let failed = jobs(&e)[0].clone();
    assert_eq!(failed.status, JobStatus::Failed);

    let again = e.jobs.retry(USER, topic_id(), failed.id).await.unwrap();
    assert_eq!(again.id, failed.id, "the retry reuses the job");
    assert_eq!(again.status, JobStatus::Queued);
    assert!(runner.run_next().await.unwrap());

    assert_eq!(jobs(&e)[0].status, JobStatus::Succeeded);
    assert_eq!(e.session(session.id).status, TutorSessionStatus::Active);
    assert_eq!(slots(&e).len(), 0);
    assert!(
        e.repo
            .integrated_problem(USER, session.id)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn a_session_abandoned_before_the_job_runs_gets_no_problem() {
    let e = env(vec![], Duration::from_millis(50)).await;
    let session = start(&e).await;
    e.sessions
        .abandon(USER, topic_id(), session.id)
        .await
        .unwrap();
    let (runner, llm) = runner(&e, vec![GOOD]);
    runner.run_next().await.unwrap();
    assert_eq!(jobs(&e)[0].status, JobStatus::Succeeded);
    assert_eq!(slots(&e).len(), 0);
    assert_eq!(llm.requests.lock().unwrap().len(), 0, "no model call spent");
    assert_eq!(e.session(session.id).status, TutorSessionStatus::Abandoned);
}

#[tokio::test]
async fn a_run_repeated_after_the_session_was_activated_does_nothing() {
    let e = env(vec![], Duration::from_millis(50)).await;
    let session = start(&e).await;
    let (runner, llm) = runner(&e, vec![GOOD]);
    runner.run_next().await.unwrap();
    let job = jobs(&e)[0].clone();
    e.repo.0.lock().unwrap().jobs[0].status = JobStatus::Failed;
    e.jobs.retry(USER, topic_id(), job.id).await.unwrap();
    runner.run_next().await.unwrap();
    assert_eq!(jobs(&e)[0].status, JobStatus::Succeeded);
    assert_eq!(e.session(session.id).status, TutorSessionStatus::Active);
    assert_eq!(llm.requests.lock().unwrap().len(), 1, "no second call");
}

#[tokio::test]
async fn a_session_closed_while_the_problem_is_stored_ends_the_job_quietly() {
    let e = env(vec![], Duration::from_millis(50)).await;
    let session = start(&e).await;
    let (runner, llm) = runner(&e, vec![GOOD]);
    // The abandon lands between the job's read of the session and its write.
    let id = session.id;
    e.repo.0.lock().unwrap().before_session_update = Some(Box::new(move |s| {
        let row = s
            .tutor_sessions
            .iter_mut()
            .find(|(_, x)| x.id == id)
            .unwrap();
        row.1.status = TutorSessionStatus::Abandoned;
    }));
    runner.run_next().await.unwrap();

    assert_eq!(jobs(&e)[0].status, JobStatus::Succeeded);
    assert_eq!(
        llm.requests.lock().unwrap().len(),
        1,
        "the problem was written"
    );
    assert_eq!(e.session(session.id).status, TutorSessionStatus::Abandoned);
    assert_eq!(slots(&e).len(), 0);
    assert!(
        e.repo
            .integrated_problem(USER, session.id)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn a_restart_after_abandoning_a_preparing_session_adopts_the_active_job() {
    let e = env(vec![], Duration::from_millis(50)).await;
    let first = start(&e).await;
    e.sessions
        .abandon(USER, topic_id(), first.id)
        .await
        .unwrap();
    let second = start(&e).await;
    assert_eq!(second.status, TutorSessionStatus::Preparing);
    let jobs_now = jobs(&e);
    assert_eq!(jobs_now.len(), 1, "no second job is enqueued");
    assert_eq!(second.preparation_job_id, Some(jobs_now[0].id));
    assert_eq!(second.preparation_job_id, first.preparation_job_id);

    let (runner, _) = runner(&e, vec![GOOD]);
    assert!(runner.run_next().await.unwrap());
    assert_eq!(e.session(first.id).status, TutorSessionStatus::Abandoned);
    assert_eq!(e.session(second.id).status, TutorSessionStatus::Active);
    assert!(
        e.repo
            .integrated_problem(USER, second.id)
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn a_finished_job_is_not_adopted_by_a_new_start() {
    let e = env(vec![], Duration::from_millis(50)).await;
    let first = start(&e).await;
    let (runner, _) = runner(&e, vec![GOOD]);
    assert!(runner.run_next().await.unwrap());
    e.sessions
        .abandon(USER, topic_id(), first.id)
        .await
        .unwrap();
    let second = start(&e).await;
    assert_eq!(jobs(&e).len(), 2);
    assert_ne!(second.preparation_job_id, first.preparation_job_id);
}

#[tokio::test]
async fn activation_counts_as_activity_for_the_idle_limit() {
    let e = env(vec![], Duration::from_millis(50)).await;
    let session = start(&e).await;
    // The job runs just before the 24 h idle mark (a late retry).
    e.advance(time::Duration::hours(24) - time::Duration::minutes(1));
    let (runner, _) = runner(&e, vec![GOOD]);
    assert!(runner.run_next().await.unwrap());
    assert_eq!(e.session(session.id).status, TutorSessionStatus::Active);
    assert_eq!(
        e.session(session.id).last_message_at,
        crate::exam_tools_tests::NOW + time::Duration::hours(24) - time::Duration::minutes(1)
    );
    e.advance(time::Duration::hours(2));
    let live = e.sessions.live_session(USER, topic_id()).await.unwrap();
    assert_eq!(live.map(|s| s.id), Some(session.id));
}

#[tokio::test]
async fn a_start_refused_for_an_active_job_leaves_no_session() {
    let e = env(vec![], Duration::from_millis(50)).await;
    // A concurrent start enqueued its job after this one looked: the store refuses.
    e.repo.0.lock().unwrap().job_insert_fault = Some(true);
    let err = e
        .sessions
        .start_final_assessment(USER, topic_id())
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            AppError::Conflict(crate::ConflictReason::SessionActive)
        ),
        "{err:?}"
    );
    assert!(
        e.sessions
            .live_session(USER, topic_id())
            .await
            .unwrap()
            .is_none()
    );
    // The abandoned session does not point at the job that was never stored.
    let stored = e.repo.0.lock().unwrap().tutor_sessions.clone();
    let abandoned: Vec<_> = stored.iter().collect();
    assert_eq!(abandoned.len(), 1);
    assert_eq!(abandoned[0].1.status, TutorSessionStatus::Abandoned);
    assert_eq!(abandoned[0].1.preparation_job_id, None);
}
