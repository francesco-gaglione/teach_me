//! `StepStarter::start`: the checks of `skills.md` §10 in order, the lesson
//! success, the lesson request guard and the final assessment status.

use domain::{
    BranchStatus, CheckVia, NextStepKind, RequestedAction, SkillKey, SkillLevel, SkillRepository,
    SkillStatus, SkillsStamps, SkillsState, TopicMode, TopicRepository, UserId,
};

use super::*;
use crate::review_tests::FakeReviews;
use crate::{NextStepService, StartOutcome, StepStarter};

const USER: UserId = UserId::OWNER;

struct Start {
    env: LessonEnv,
    starter: StepStarter,
    steps: Arc<NextStepService>,
}

fn key(s: &str) -> SkillKey {
    SkillKey::parse(s).unwrap()
}

fn action(kind: NextStepKind, branch: Option<&str>, via: Option<CheckVia>) -> RequestedAction {
    RequestedAction {
        kind,
        branch_key: branch.map(key),
        via,
    }
}

fn lesson_action() -> RequestedAction {
    action(NextStepKind::Lesson, Some("main"), Some(CheckVia::Lesson))
}

/// A ready topic with a confirmed flat map of four skills, the branch
/// `learning` and every skill at level 1: the next step is a lesson.
async fn start() -> Start {
    start_with(vec![]).await
}

async fn start_with(scripts: Vec<Vec<Step>>) -> Start {
    let env = LessonEnv::new(scripts).await;
    let repo = env.f.repo.clone();
    let steps = Arc::new(NextStepService::new(
        repo.clone(),
        repo.clone(),
        Arc::new(FakeReviews::default()),
        repo.clone(),
        repo.clone(),
        env.f.clock.clone(),
    ));
    let starter = StepStarter::new(
        steps.clone(),
        Arc::new(env.lessons()),
        repo.clone(),
        repo.clone(),
        env.f.clock.clone(),
    );
    let s = Start {
        env,
        starter,
        steps,
    };
    let at = datetime!(2026-11-29 10:00:00 UTC);
    let tree = super::generation::skill_tree();
    s.env
        .f
        .repo
        .replace_tree(USER, s.env.f.topic, tree.branches())
        .await
        .unwrap();
    let stamps = SkillsStamps {
        version: Some(1),
        proposed_at: Some(at),
        confirmed_at: Some(at),
    };
    assert!(
        s.env
            .f
            .repo
            .transition_skills_state(
                USER,
                s.env.f.topic,
                SkillsState::None,
                SkillsState::Confirmed,
                stamps,
                at
            )
            .await
            .unwrap()
    );
    s.set_branch(BranchStatus::Learning).await;
    s.levels(1).await;
    s
}

impl Start {
    async fn set_branch(&self, status: BranchStatus) {
        self.env
            .f
            .repo
            .set_branch_status(USER, self.env.f.topic, &key("main"), status)
            .await
            .unwrap();
    }

    async fn levels(&self, level: u8) {
        let branches = self
            .env
            .f
            .repo
            .branches(USER, self.env.f.topic)
            .await
            .unwrap();
        for mut skill in branches.into_iter().flat_map(|b| b.skills) {
            skill.level = SkillLevel::new(level).unwrap();
            skill.peak_level = skill.level;
            self.env
                .f
                .repo
                .update_skill(USER, self.env.f.topic, &skill)
                .await
                .unwrap();
        }
    }

    async fn retire_all(&self) {
        let branches = self
            .env
            .f
            .repo
            .branches(USER, self.env.f.topic)
            .await
            .unwrap();
        for mut skill in branches.into_iter().flat_map(|b| b.skills) {
            skill.status = SkillStatus::Retired;
            self.env
                .f
                .repo
                .update_skill(USER, self.env.f.topic, &skill)
                .await
                .unwrap();
        }
    }

    fn standard(&self) {
        self.env.f.repo.0.lock().unwrap().topics[0].tutoring_mode = TopicMode::Standard;
    }

    async fn go(&self, a: RequestedAction) -> Result<StartOutcome, AppError> {
        self.starter.start(USER, self.env.f.topic, a).await
    }

    async fn refusal(&self, a: RequestedAction) -> AppError {
        self.go(a).await.expect_err("the start must be refused")
    }

    fn jobs_of_generation(&self) -> usize {
        self.env
            .f
            .repo
            .0
            .lock()
            .unwrap()
            .jobs
            .iter()
            .filter(|j| j.kind == JobKind::LessonGeneration)
            .count()
    }

    fn job_count_check(&self) -> usize {
        self.jobs_of_generation()
    }

    fn last_via(&self) -> Option<CheckVia> {
        self.env.f.repo.0.lock().unwrap().topics[0].last_check_via
    }
}

fn is_conflict(e: &AppError, reason: ConflictReason) -> bool {
    matches!(e, AppError::Conflict(r) if *r == reason)
}

// ---------------------------------------------------------------- checks

#[tokio::test]
async fn check_1_a_kind_that_is_never_startable_is_a_validation_error() {
    let s = start().await;
    for kind in [
        NextStepKind::ConfirmSkills,
        NextStepKind::Reviews,
        NextStepKind::Wait,
        NextStepKind::Completed,
        NextStepKind::Unguided,
    ] {
        let e = s.refusal(action(kind, None, None)).await;
        assert!(matches!(e, AppError::Validation(_)), "{kind:?}: {e:?}");
    }
    assert_eq!(s.jobs_of_generation(), 0);
}

#[tokio::test]
async fn check_2_a_confirmed_topic_without_active_skills_is_refused_in_both_modes() {
    let s = start().await;
    s.retire_all().await;
    let e = s.refusal(lesson_action()).await;
    assert!(is_conflict(&e, ConflictReason::NoActiveSkills), "{e:?}");
    s.standard();
    let e = s
        .refusal(action(NextStepKind::FinalAssessment, None, None))
        .await;
    assert!(is_conflict(&e, ConflictReason::NoActiveSkills), "{e:?}");
}

#[tokio::test]
async fn check_3_standard_mode_accepts_only_an_unlocked_final_assessment() {
    let s = start().await;
    s.standard();
    // Any other kind.
    let e = s.refusal(lesson_action()).await;
    assert!(is_conflict(&e, ConflictReason::AssessmentLocked), "{e:?}");
    let e = s
        .refusal(action(NextStepKind::Diagnostic, Some("main"), None))
        .await;
    assert!(is_conflict(&e, ConflictReason::AssessmentLocked), "{e:?}");
    // The final assessment with skills below target.
    let fin = || action(NextStepKind::FinalAssessment, None, Some(CheckVia::Chat));
    let e = s.refusal(fin()).await;
    assert!(is_conflict(&e, ConflictReason::AssessmentLocked), "{e:?}");
    // Unlocked: the flow is not built yet (check 6), and no branch needs to
    // be passed in standard mode.
    s.levels(4).await;
    let e = s.refusal(fin()).await;
    assert!(matches!(e, AppError::NotImplemented), "{e:?}");
}

#[tokio::test]
async fn check_4_socratic_refuses_what_is_not_the_next_step() {
    let s = start().await;
    // Another kind.
    let e = s
        .refusal(action(NextStepKind::Diagnostic, Some("main"), None))
        .await;
    assert!(is_conflict(&e, ConflictReason::NotNextStep), "{e:?}");
    // Another branch, or none.
    for branch in [Some("other"), None] {
        let e = s
            .refusal(action(NextStepKind::Lesson, branch, Some(CheckVia::Lesson)))
            .await;
        assert!(is_conflict(&e, ConflictReason::NotNextStep), "{e:?}");
    }
    // A mode the step does not offer.
    let e = s
        .refusal(action(
            NextStepKind::Lesson,
            Some("main"),
            Some(CheckVia::Chat),
        ))
        .await;
    assert!(is_conflict(&e, ConflictReason::NotNextStep), "{e:?}");
    assert_eq!(s.jobs_of_generation(), 0);
}

#[tokio::test]
async fn check_5_a_step_with_a_lesson_to_open_is_a_conflict() {
    let s = start().await;
    // Any unfinished lesson of the topic is the lesson step's (interim rule).
    s.env
        .store_lesson_in(TopicMode::Socratic, lesson_doc(), plan_json())
        .await;
    let e = s.refusal(lesson_action()).await;
    assert!(is_conflict(&e, ConflictReason::StepInProgress), "{e:?}");
    assert_eq!(s.jobs_of_generation(), 0);
}

#[tokio::test]
async fn check_6_other_kinds_that_pass_every_check_are_not_implemented() {
    let s = start().await;
    s.set_branch(BranchStatus::NotStarted).await;
    for via in [Some(CheckVia::Chat), Some(CheckVia::Lesson), None] {
        let e = s
            .refusal(action(NextStepKind::Diagnostic, Some("main"), via))
            .await;
        assert!(matches!(e, AppError::NotImplemented), "{e:?}");
    }
    assert_eq!(s.jobs_of_generation(), 0);
    assert_eq!(s.last_via(), None);
}

#[tokio::test]
async fn the_checks_run_in_the_order_of_the_contract() {
    let s = start().await;
    // 1 before 2: no active skills and a kind that is never startable.
    s.retire_all().await;
    let e = s.refusal(action(NextStepKind::Wait, None, None)).await;
    assert!(matches!(e, AppError::Validation(_)), "{e:?}");
    // 2 before 4: no active skills and an action that is not the step.
    let e = s.refusal(lesson_action()).await;
    assert!(is_conflict(&e, ConflictReason::NoActiveSkills), "{e:?}");

    // 4 before 5: a lesson to open and a mode the step does not offer.
    let s = start().await;
    s.env
        .store_lesson_in(TopicMode::Socratic, lesson_doc(), plan_json())
        .await;
    let e = s
        .refusal(action(
            NextStepKind::Lesson,
            Some("main"),
            Some(CheckVia::Chat),
        ))
        .await;
    assert!(is_conflict(&e, ConflictReason::NotNextStep), "{e:?}");

    // 3 before 6: standard mode and a kind that would be `501`.
    let s = start().await;
    s.standard();
    let e = s
        .refusal(action(NextStepKind::Diagnostic, Some("main"), None))
        .await;
    assert!(is_conflict(&e, ConflictReason::AssessmentLocked), "{e:?}");

    // 4 before 6: a diagnostic that would be `501` is not the lesson step.
    let s = start().await;
    s.env
        .store_lesson_in(TopicMode::Socratic, lesson_doc(), plan_json())
        .await;
    let e = s
        .refusal(action(NextStepKind::Diagnostic, Some("main"), None))
        .await;
    assert!(is_conflict(&e, ConflictReason::NotNextStep), "{e:?}");
}

// --------------------------------------------------------------- success

#[tokio::test]
async fn a_lesson_start_queues_the_generation_job_and_saves_the_via() {
    let s = start().await;
    let StartOutcome::Lesson(job) = s.go(lesson_action()).await.unwrap();
    assert_eq!(job.kind, JobKind::LessonGeneration);
    assert_eq!(job.topic_id, s.env.f.topic);
    assert_eq!(job.status, JobStatus::Queued);
    assert_eq!(s.jobs_of_generation(), 1);
    assert_eq!(s.last_via(), Some(CheckVia::Lesson));
    // The same job as `POST /topics/{id}/lessons`: the step is now a wait.
    let e = s.refusal(lesson_action()).await;
    assert!(is_conflict(&e, ConflictReason::NotNextStep), "{e:?}");
}

#[tokio::test]
async fn a_lesson_start_without_via_is_a_lesson_start() {
    let s = start().await;
    s.go(action(NextStepKind::Lesson, Some("main"), None))
        .await
        .unwrap();
    assert_eq!(s.last_via(), Some(CheckVia::Lesson));
}

#[tokio::test]
async fn a_topic_that_is_not_ready_keeps_the_generation_rule() {
    let s = start().await;
    s.env.f.repo.0.lock().unwrap().topics[0].state = TopicState::Researching;
    let e = s.refusal(lesson_action()).await;
    assert!(is_conflict(&e, ConflictReason::TopicNotReady), "{e:?}");
    // The choice is saved before the admission rules run.
    assert_eq!(s.job_count_check(), 0);
}

// ------------------------------------------------------ lessons guard

#[tokio::test]
async fn the_lesson_request_guard_follows_the_mode_and_the_step() {
    let s = start().await;
    let guard = || s.steps.require_lesson_step(USER, s.env.f.topic);
    // Socratic and the step is a lesson: allowed.
    guard().await.unwrap();
    // Socratic and the step is a diagnostic: refused.
    s.set_branch(BranchStatus::NotStarted).await;
    let e = guard().await.unwrap_err();
    assert!(is_conflict(&e, ConflictReason::NotNextStep), "{e:?}");
    // Standard: no constraint, whatever the step.
    s.standard();
    guard().await.unwrap();
    // Another user's topic is not found.
    let e = s
        .steps
        .require_lesson_step(UserId::new(uuid::Uuid::from_u128(99)), s.env.f.topic)
        .await
        .unwrap_err();
    assert!(matches!(e, AppError::NotFound), "{e:?}");
}

#[tokio::test]
async fn a_lesson_started_on_a_socratic_topic_is_stored_as_socratic() {
    let plan = super::generation::with_skill_keys(plan_json(), &["stop", "stop", "tempo", "iso"]);
    let s = start_with(vec![say(&plan.to_string()), say(&lesson_doc().to_string())]).await;
    let StartOutcome::Lesson(job) = s.go(lesson_action()).await.unwrap();
    assert!(s.env.runner().run_next().await.unwrap());
    let job = s.env.job(job.id);
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let Some(JobResult::LessonGeneration { lesson_id, .. }) = job.result else {
        panic!("no lesson in {job:?}");
    };
    assert_eq!(s.env.lesson(lesson_id).tutoring_mode, TopicMode::Socratic);
}
