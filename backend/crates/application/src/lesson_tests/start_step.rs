//! `StepStarter::start`: the checks of `skills.md` §10 in order, the lesson
//! success, the lesson request guard and the final assessment status.

use domain::{
    BranchStatus, CheckVia, NextStepKind, RequestedAction, SkillKey, SkillLevel, SkillRepository,
    SkillStatus, SkillsStamps, SkillsState, TopicMode, TopicRepository, UserId,
};

use super::*;
use crate::review_tests::FakeReviews;
use crate::{
    NextStepService, SkillEvidence, StartOutcome, StepStarter, SurpriseChecks, TutorSessionService,
};

const USER: UserId = UserId::OWNER;

struct Start {
    env: LessonEnv,
    starter: StepStarter,
    steps: Arc<NextStepService>,
    sessions: Arc<TutorSessionService>,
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
    let recorder = Arc::new(SkillEvidence::new(
        repo.clone(),
        repo.clone(),
        env.f.clock.clone(),
        Arc::new(SeqIds::default()),
        Arc::new(crate::DiagnosisHistory::new(
            repo.clone(),
            repo.clone(),
            repo.clone(),
        )),
    ));
    let sessions = Arc::new(TutorSessionService::new(
        repo.clone(),
        repo.clone(),
        repo.clone(),
        repo.clone(),
        repo.clone(),
        Arc::new(SurpriseChecks::new(
            repo.clone(),
            repo.clone(),
            recorder,
            env.f.clock.clone(),
        )),
        env.f.events.clone(),
        env.f.clock.clone(),
        Arc::new(SeqIds::default()),
        crate::fakes::job_service(&repo, env.f.events.clone(), env.f.clock.clone()),
    ));
    let starter = StepStarter::new(
        steps.clone(),
        Arc::new(env.lessons()),
        repo.clone(),
        repo.clone(),
        sessions.clone(),
        env.f.clock.clone(),
    );
    let mut env = env;
    // The path of a socratic topic: the generation resolves it as production,
    // with the surprise check picker wired.
    env.f.repo.0.lock().unwrap().topics[0].tutoring_mode = TopicMode::Socratic;
    env.surprise = Some(Arc::new(crate::SurpriseChecks::new(
        repo.clone(),
        repo.clone(),
        env.skill_evidence(),
        env.f.clock.clone(),
    )));
    let s = Start {
        env,
        starter,
        steps,
        sessions,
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

    /// The first skill's recheck is due: the step becomes a `recheck`.
    async fn set_recheck_due(&self) {
        let branches = self
            .env
            .f
            .repo
            .branches(USER, self.env.f.topic)
            .await
            .unwrap();
        let mut skill = branches[0].skills[0].clone();
        skill.recheck_due_at =
            Some(domain::Clock::now(&*self.env.f.clock) - time::Duration::hours(1));
        self.env
            .f
            .repo
            .update_skill(USER, self.env.f.topic, &skill)
            .await
            .unwrap();
    }

    /// The only job of the topic, as it was queued.
    fn queued_job(&self) -> Job {
        let s = self.env.f.repo.0.lock().unwrap();
        let mut jobs = s
            .jobs
            .iter()
            .filter(|j| j.kind == JobKind::LessonGeneration);
        let job = jobs.next().expect("a generation job").clone();
        assert!(jobs.next().is_none(), "one generation job");
        job
    }

    fn spec_of(job: &Job) -> (domain::LessonKind, Option<String>) {
        let spec = job.lesson_spec.as_ref().expect("a lesson spec");
        (
            spec.kind(),
            spec.branch_key().map(|k| k.as_str().to_owned()),
        )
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
    // Unlocked, no branch needs to be passed in standard mode: in chat the
    // final assessment opens a session that waits for its preparation.
    s.levels(4).await;
    let StartOutcome::Chat(session) = s.go(fin()).await.unwrap() else {
        panic!("a chat start opens a session");
    };
    assert_eq!(session.status, domain::TutorSessionStatus::Preparing);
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
    // The unfinished lesson of the step's kind and branch is the one to open.
    s.env
        .store_open_lesson(domain::LessonKind::Lesson, Some("main"))
        .await;
    let e = s.refusal(lesson_action()).await;
    assert!(is_conflict(&e, ConflictReason::StepInProgress), "{e:?}");
    assert_eq!(s.jobs_of_generation(), 0);
}

#[tokio::test]
async fn check_6_a_recheck_as_a_lesson_is_not_implemented() {
    // In chat the diagnostic, the recheck and the assessments open a session
    // (below).
    // A recheck is a chat-only step: with no `via` (a lesson) it is 501.
    let s = start().await;
    s.set_recheck_due().await;
    let step = s.steps.next(USER, s.env.f.topic).await.unwrap();
    assert_eq!(step.kind, NextStepKind::Recheck);
    let e = s
        .refusal(RequestedAction {
            kind: NextStepKind::Recheck,
            branch_key: step.branch_key.clone(),
            via: None,
        })
        .await;
    assert!(matches!(e, AppError::NotImplemented), "{e:?}");
    assert_eq!(s.jobs_of_generation(), 0);
    assert_eq!(s.last_via(), None);
    assert_eq!(s.stored_sessions().len(), 0);
}

#[tokio::test]
async fn assessments_in_chat_open_a_session() {
    let s = start().await;
    s.levels(4).await;
    s.set_branch(BranchStatus::AssessmentReady).await;
    let StartOutcome::Chat(session) = s
        .go(action(
            NextStepKind::BranchAssessment,
            Some("main"),
            Some(CheckVia::Chat),
        ))
        .await
        .unwrap()
    else {
        panic!("a chat start opens a session");
    };
    assert_eq!(session.status, domain::TutorSessionStatus::Active);
    assert_eq!(
        session.assessment_kind,
        Some(domain::AssessmentKind::Branch)
    );
    assert_eq!(s.jobs_of_generation(), 0);
    assert_eq!(s.last_via(), Some(CheckVia::Chat));
    assert_eq!(s.stored_sessions().len(), 1);
}

#[tokio::test]
async fn a_socratic_final_assessment_in_chat_waits_for_its_preparation() {
    let s = start().await;
    s.levels(4).await;
    s.set_branch(BranchStatus::Passed).await;
    let StartOutcome::Chat(session) = s
        .go(action(
            NextStepKind::FinalAssessment,
            None,
            Some(CheckVia::Chat),
        ))
        .await
        .unwrap()
    else {
        panic!("a chat start opens a session");
    };
    assert_eq!(session.status, domain::TutorSessionStatus::Preparing);
    assert_eq!(s.last_via(), Some(CheckVia::Chat));
}

#[tokio::test]
async fn check_3_a_locked_socratic_assessment_is_assessment_locked_in_chat_too() {
    let s = start().await;
    // Skills below target: both assessments are locked, not "not the next step".
    for a in [
        action(
            NextStepKind::BranchAssessment,
            Some("main"),
            Some(CheckVia::Chat),
        ),
        action(NextStepKind::FinalAssessment, None, Some(CheckVia::Chat)),
    ] {
        let e = s.refusal(a).await;
        assert!(is_conflict(&e, ConflictReason::AssessmentLocked), "{e:?}");
    }
    assert_eq!(s.last_via(), None);
    assert_eq!(s.stored_sessions().len(), 0);
}

// ------------------------------------------------------- chat sessions

fn diagnostic_chat() -> RequestedAction {
    action(NextStepKind::Diagnostic, Some("main"), Some(CheckVia::Chat))
}

impl Start {
    fn stored_sessions(&self) -> Vec<domain::TutorSession> {
        let s = self.env.f.repo.0.lock().unwrap();
        s.tutor_sessions.iter().map(|(_, x)| x.clone()).collect()
    }

    fn stored_slots(&self) -> Vec<domain::Slot> {
        let s = self.env.f.repo.0.lock().unwrap();
        s.tutor_slots.iter().map(|(_, x)| x.clone()).collect()
    }

    /// Makes the first skill's recheck due: the step becomes a `recheck`.
    async fn due_recheck(&self) -> SkillKey {
        let branches = self
            .env
            .f
            .repo
            .branches(USER, self.env.f.topic)
            .await
            .unwrap();
        let mut skill = branches.into_iter().flat_map(|b| b.skills).next().unwrap();
        skill.recheck_due_at =
            Some(domain::Clock::now(self.env.f.clock.as_ref()) - time::Duration::hours(1));
        self.env
            .f
            .repo
            .update_skill(USER, self.env.f.topic, &skill)
            .await
            .unwrap();
        skill.key
    }
}

fn recheck_chat() -> RequestedAction {
    RequestedAction {
        kind: NextStepKind::Recheck,
        // The step carries the branch of the skill.
        branch_key: Some(key("main")),
        via: Some(CheckVia::Chat),
    }
}

#[tokio::test]
async fn a_diagnostic_in_chat_opens_a_diagnostic_session_for_the_branch() {
    let s = start().await;
    s.set_branch(BranchStatus::NotStarted).await;
    let StartOutcome::Chat(session) = s.go(diagnostic_chat()).await.unwrap() else {
        panic!("a chat start must answer with a session");
    };
    assert_eq!(session.mode, domain::TutorMode::Diagnostic);
    assert_eq!(session.branch_key, Some(key("main")));
    assert_eq!(session.opened_from, domain::OpenedFrom::NextStep);
    assert_eq!(session.status, domain::TutorSessionStatus::Active);
    assert_eq!(s.stored_sessions(), vec![session]);
    assert_eq!(s.last_via(), Some(CheckVia::Chat));
    assert_eq!(s.jobs_of_generation(), 0);
}

#[tokio::test]
async fn a_recheck_in_chat_opens_a_surprise_session_with_its_slot_on_the_skill() {
    let s = start().await;
    let skill = s.due_recheck().await;
    let StartOutcome::Chat(session) = s.go(recheck_chat()).await.unwrap() else {
        panic!("a chat start must answer with a session");
    };
    assert_eq!(session.mode, domain::TutorMode::Surprise);
    assert!(session.for_recheck);
    assert_eq!(s.last_via(), Some(CheckVia::Chat));
    let slots = s.stored_slots();
    assert_eq!(slots.len(), 1);
    let slot = &slots[0];
    assert_eq!(slot.session_id, session.id);
    assert_eq!(slot.plan.kind, domain::SlotKind::Surprise);
    assert_eq!(slot.plan.skill_key, Some(skill));
    assert_eq!(slot.status, domain::SlotStatus::Open);
    assert_eq!(slot.question_text, None);
    assert!(slot.plan.rubric.as_deref().is_some_and(|r| !r.is_empty()));
}

#[tokio::test]
async fn an_open_exam_session_of_another_step_refuses_the_start_and_changes_nothing() {
    let s = start().await;
    s.set_branch(BranchStatus::NotStarted).await;
    s.go(diagnostic_chat()).await.unwrap();
    // A recheck that became the step while the diagnostic is open.
    s.due_recheck().await;
    let e = s.refusal(recheck_chat()).await;
    assert!(is_conflict(&e, ConflictReason::SessionActive), "{e:?}");
    assert_eq!(s.stored_sessions().len(), 1);
}

/// The start of the same step again answers the open session and writes nothing.
async fn assert_resumed(s: &Start, a: RequestedAction, opened: &domain::TutorSession) {
    let before = (s.stored_sessions(), s.stored_slots());
    let StartOutcome::ChatResumed(again) = s.go(a).await.unwrap() else {
        panic!("the same step must resume its open session");
    };
    assert_eq!(again.id, opened.id);
    assert_eq!((s.stored_sessions(), s.stored_slots()), before);
}

#[tokio::test]
async fn the_same_diagnostic_start_again_resumes_its_session() {
    let s = start().await;
    s.set_branch(BranchStatus::NotStarted).await;
    let StartOutcome::Chat(session) = s.go(diagnostic_chat()).await.unwrap() else {
        panic!("a chat start must answer with a session");
    };
    assert_resumed(&s, diagnostic_chat(), &session).await;
}

#[tokio::test]
async fn the_same_recheck_start_again_resumes_its_session() {
    let s = start().await;
    s.due_recheck().await;
    let StartOutcome::Chat(session) = s.go(recheck_chat()).await.unwrap() else {
        panic!("a chat start must answer with a session");
    };
    assert_resumed(&s, recheck_chat(), &session).await;
    // The step is still the recheck: nothing finished it.
    assert_eq!(
        s.steps.next(USER, s.env.f.topic).await.unwrap().kind,
        NextStepKind::Recheck
    );
}

#[tokio::test]
async fn the_same_assessment_starts_again_resume_their_sessions() {
    let s = start().await;
    s.levels(4).await;
    s.set_branch(BranchStatus::AssessmentReady).await;
    let branch = || {
        action(
            NextStepKind::BranchAssessment,
            Some("main"),
            Some(CheckVia::Chat),
        )
    };
    let StartOutcome::Chat(session) = s.go(branch()).await.unwrap() else {
        panic!("a chat start must answer with a session");
    };
    assert_resumed(&s, branch(), &session).await;

    let s = start().await;
    s.levels(4).await;
    s.set_branch(BranchStatus::Passed).await;
    let fin = || action(NextStepKind::FinalAssessment, None, Some(CheckVia::Chat));
    let StartOutcome::Chat(session) = s.go(fin()).await.unwrap() else {
        panic!("a chat start must answer with a session");
    };
    assert_resumed(&s, fin(), &session).await;
}

#[tokio::test]
async fn the_loser_of_a_double_tap_resumes_the_winners_session_of_the_same_step() {
    let s = start().await;
    s.set_branch(BranchStatus::NotStarted).await;
    // The other tap's diagnostic is stored between our read and our insert.
    let won = domain::TutorSession::diagnostic(
        domain::TutorSessionId::new(uuid::Uuid::from_u128(902)),
        s.env.f.topic,
        key("main"),
        domain::OpenedFrom::NextStep,
        domain::Clock::now(s.env.f.clock.as_ref()),
    );
    s.env.f.repo.0.lock().unwrap().race_winner = Some(won.clone());
    let StartOutcome::ChatResumed(session) = s.go(diagnostic_chat()).await.unwrap() else {
        panic!("the loser must resume the same step's session");
    };
    assert_eq!(session.id, won.id);
    assert_eq!(s.stored_sessions().len(), 1);
}

#[tokio::test]
async fn the_loser_of_a_race_with_another_steps_session_gets_session_active() {
    let s = start().await;
    s.set_branch(BranchStatus::NotStarted).await;
    // The winner's session is a diagnostic of another branch.
    let won = domain::TutorSession::diagnostic(
        domain::TutorSessionId::new(uuid::Uuid::from_u128(903)),
        s.env.f.topic,
        key("other"),
        domain::OpenedFrom::NextStep,
        domain::Clock::now(s.env.f.clock.as_ref()),
    );
    s.env.f.repo.0.lock().unwrap().race_winner = Some(won);
    let e = s.refusal(diagnostic_chat()).await;
    assert!(is_conflict(&e, ConflictReason::SessionActive), "{e:?}");
}

#[tokio::test]
async fn a_recheck_session_on_another_skill_is_not_resumed() {
    let s = start().await;
    let first = s.due_recheck().await;
    s.go(recheck_chat()).await.unwrap();
    // Another skill's recheck is older, so it becomes the step.
    let branches = s.env.f.repo.branches(USER, s.env.f.topic).await.unwrap();
    let mut other = branches
        .into_iter()
        .flat_map(|b| b.skills)
        .find(|k| k.key != first)
        .unwrap();
    other.recheck_due_at =
        Some(domain::Clock::now(s.env.f.clock.as_ref()) - time::Duration::hours(5));
    s.env
        .f
        .repo
        .update_skill(USER, s.env.f.topic, &other)
        .await
        .unwrap();
    let e = s.refusal(recheck_chat()).await;
    assert!(is_conflict(&e, ConflictReason::SessionActive), "{e:?}");
    assert_eq!(s.stored_sessions().len(), 1);
}

#[tokio::test]
async fn a_recheck_whose_answer_awaits_its_grade_is_not_offered_again() {
    let s = start().await;
    let skill = s.due_recheck().await;
    let StartOutcome::Chat(session) = s.go(recheck_chat()).await.unwrap() else {
        panic!("a chat start must answer with a session");
    };
    // The learner answered, the Grader was late: the slot is pending and the
    // session is closed, but `recheck_due_at` is untouched.
    {
        let mut st = s.env.f.repo.0.lock().unwrap();
        for (_, slot) in &mut st.tutor_slots {
            slot.leave_pending("q".into(), domain::MessageId::new(uuid::Uuid::from_u128(7)))
                .unwrap();
        }
        for (_, x) in &mut st.tutor_sessions {
            x.status = domain::TutorSessionStatus::Finished;
        }
    }
    let repo = s.env.f.repo.clone();
    let steps = NextStepService::new(
        repo.clone(),
        repo.clone(),
        Arc::new(FakeReviews::default()),
        repo.clone(),
        repo.clone(),
        s.env.f.clock.clone(),
    );
    // Without the sessions port the recheck would be offered again.
    assert_eq!(
        steps.next(USER, s.env.f.topic).await.unwrap().kind,
        NextStepKind::Recheck
    );
    let steps = steps.with_chat_assessments(repo);
    let step = steps.next(USER, s.env.f.topic).await.unwrap();
    assert_ne!(step.kind, NextStepKind::Recheck, "{step:?}");
    assert_ne!(step.skill_key, Some(skill));
    assert!(session.for_recheck);
}

#[tokio::test]
async fn a_refused_start_does_not_save_the_via() {
    let s = start().await;
    s.set_branch(BranchStatus::NotStarted).await;
    s.go(diagnostic_chat()).await.unwrap();
    s.env
        .f
        .repo
        .update_last_check_via(USER, s.env.f.topic, CheckVia::Lesson)
        .await
        .unwrap();
    // Refused by the open diagnostic: the recheck is another step's session.
    s.due_recheck().await;
    let e = s.refusal(recheck_chat()).await;
    assert!(is_conflict(&e, ConflictReason::SessionActive), "{e:?}");
    assert_eq!(s.last_via(), Some(CheckVia::Lesson));
}

#[tokio::test]
async fn a_start_finishes_an_open_free_session_and_voids_nothing_it_did_not_ask() {
    let s = start().await;
    s.set_branch(BranchStatus::NotStarted).await;
    let free = s
        .sessions
        .open(USER, s.env.f.topic, domain::OpenedFrom::AskAgent)
        .await
        .unwrap()
        .session;
    let StartOutcome::Chat(session) = s.go(diagnostic_chat()).await.unwrap() else {
        panic!("a chat start must answer with a session");
    };
    let stored = s.stored_sessions();
    assert_eq!(stored.len(), 2);
    let old = stored.iter().find(|x| x.id == free.id).unwrap();
    assert_eq!(old.status, domain::TutorSessionStatus::Finished);
    assert!(old.finished_at.is_some());
    assert_eq!(old.result.as_ref().unwrap().passed, None);
    assert_eq!(session.status, domain::TutorSessionStatus::Active);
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
        .store_open_lesson(domain::LessonKind::Lesson, Some("main"))
        .await;
    let e = s
        .refusal(action(
            NextStepKind::Lesson,
            Some("main"),
            Some(CheckVia::Chat),
        ))
        .await;
    assert!(is_conflict(&e, ConflictReason::NotNextStep), "{e:?}");

    // 3 before 6: standard mode and a kind that is not the final assessment.
    let s = start().await;
    s.standard();
    let e = s
        .refusal(action(NextStepKind::Diagnostic, Some("main"), None))
        .await;
    assert!(is_conflict(&e, ConflictReason::AssessmentLocked), "{e:?}");

    // 4 before 6: a diagnostic is not the lesson step.
    let s = start().await;
    s.env
        .store_open_lesson(domain::LessonKind::Lesson, Some("main"))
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
    let StartOutcome::Lesson(job) = s.go(lesson_action()).await.unwrap() else {
        panic!("a lesson start must answer with a job");
    };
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

// ----------------------------------------------- kinds and generation

#[tokio::test]
async fn each_kind_queues_a_generation_job_with_its_kind_and_the_steps_branch() {
    use domain::LessonKind::{BranchAssessment, Diagnostic, FinalAssessment, Lesson};
    // (kind, skill level, branch status, branch sent, expected spec)
    let cases = [
        (
            NextStepKind::Lesson,
            1,
            BranchStatus::Learning,
            Some("main"),
            Lesson,
            Some("main"),
        ),
        (
            NextStepKind::Diagnostic,
            0,
            BranchStatus::NotStarted,
            Some("main"),
            Diagnostic,
            Some("main"),
        ),
        (
            NextStepKind::BranchAssessment,
            4,
            BranchStatus::AssessmentReady,
            Some("main"),
            BranchAssessment,
            Some("main"),
        ),
        (
            NextStepKind::FinalAssessment,
            4,
            BranchStatus::Passed,
            None,
            FinalAssessment,
            None,
        ),
    ];
    for (step, level, status, sent, kind, branch) in cases {
        for via in [Some(CheckVia::Lesson), None] {
            let s = start().await;
            s.levels(level).await;
            s.set_branch(status).await;
            let StartOutcome::Lesson(job) = s.go(action(step, sent, via)).await.unwrap() else {
                panic!("a lesson start must answer with a job");
            };
            assert_eq!(job.status, JobStatus::Queued);
            assert_eq!(s.queued_job().id, job.id);
            assert_eq!(
                Start::spec_of(&job),
                (kind, branch.map(str::to_owned)),
                "{step:?} via {via:?}"
            );
            assert_eq!(s.last_via(), Some(CheckVia::Lesson));
        }
    }
}

#[tokio::test]
async fn a_standard_final_assessment_is_a_final_assessment_job_with_no_branch() {
    // A branch sent by the client is not the final assessment's.
    for sent in [None, Some("main")] {
        let s = start().await;
        s.standard();
        s.levels(4).await;
        let StartOutcome::Lesson(job) = s
            .go(action(
                NextStepKind::FinalAssessment,
                sent,
                Some(CheckVia::Lesson),
            ))
            .await
            .unwrap()
        else {
            panic!("a lesson start must answer with a job");
        };
        assert_eq!(
            Start::spec_of(&job),
            (domain::LessonKind::FinalAssessment, None),
            "{sent:?}"
        );
    }
}

#[tokio::test]
async fn a_started_lesson_is_generated_as_a_socratic_one_and_stored_with_its_branch_and_skills() {
    let plan = super::generation::with_skill_keys(plan_json(), &["stop", "stop", "tempo", "iso"]);
    let s = start_with(vec![
        say(&plan.to_string()),
        say(&socratic_doc(Some("stop")).to_string()),
    ])
    .await;
    let StartOutcome::Lesson(job) = s.go(lesson_action()).await.unwrap() else {
        panic!("a lesson start must answer with a job");
    };
    assert!(s.env.runner().run_next().await.unwrap());
    let job = s.env.job(job.id);
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let Some(JobResult::LessonGeneration { lesson_id, .. }) = job.result else {
        panic!("no lesson in {job:?}");
    };
    let lesson = s.env.lesson(lesson_id);
    assert_eq!(lesson.tutoring_mode, TopicMode::Socratic);
    assert_eq!(lesson.kind, domain::LessonKind::Lesson);
    assert_eq!(lesson.branch_key, Some(key("main")));
    assert_eq!(lesson.skill_keys, vec![key("stop")]);
    // The Generator was told the mode, with no surprise check (no skill is
    // at level 2 yet).
    {
        let calls = s.env.f.llm.requests.lock().unwrap();
        let context = &calls[1].system[1].text;
        assert!(
            context.contains("Modalità: socratic\nControllo a sorpresa: nessuno."),
            "{context}"
        );
    }
    // And the lesson is now the step's lesson to open.
    let step = s.steps.next(USER, s.env.f.topic).await.unwrap();
    assert_eq!(step.lesson_id, Some(lesson_id));
}

#[tokio::test]
async fn a_socratic_lesson_that_breaks_the_socratic_rules_fails_validation() {
    // `lesson_doc()` has no prediction block.
    let plan = super::generation::with_skill_keys(plan_json(), &["stop", "stop", "tempo", "iso"]);
    let bad = lesson_doc().to_string();
    let s = start_with(vec![
        say(&plan.to_string()),
        say(&bad),
        say(&bad),
        say(&bad),
    ])
    .await;
    let StartOutcome::Lesson(job) = s.go(lesson_action()).await.unwrap() else {
        panic!("a lesson start must answer with a job");
    };
    assert!(s.env.runner().run_next().await.unwrap());
    let job = s.env.job(job.id);
    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(job.error.unwrap().code, domain::JobErrorCode::InvalidOutput);
    assert_eq!(s.env.lesson_rows(), 0);
    let calls = s.env.f.llm.requests.lock().unwrap();
    assert!(
        format!("{:?}", calls[2].messages).contains("socratic_structure"),
        "{:?}",
        calls[2].messages
    );
}

#[tokio::test]
async fn the_surprise_check_is_picked_for_the_job_and_checked_by_the_validator() {
    let plan = super::generation::with_skill_keys(plan_json(), &["stop", "stop", "tempo", "iso"]);
    // The surprise skill is the highest level, then the first by position.
    let wrong = {
        let mut d = socratic_doc(Some("stop"));
        let blocks = d["blocks"].as_array_mut().unwrap();
        let oa = blocks
            .iter_mut()
            .find(|b| b["type"] == "open_answer")
            .unwrap();
        oa["purpose"] = json!("surprise_check");
        oa["skill"] = json!("iso");
        d
    };
    let right = {
        let mut d = wrong.clone();
        let oa = d["blocks"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|b| b["type"] == "open_answer")
            .unwrap();
        oa["skill"] = json!("stop");
        d
    };
    let s = start_with(vec![
        say(&plan.to_string()),
        say(&wrong.to_string()),
        say(&right.to_string()),
    ])
    .await;
    s.levels(2).await;
    let StartOutcome::Lesson(job) = s.go(lesson_action()).await.unwrap() else {
        panic!("a lesson start must answer with a job");
    };
    assert!(s.env.runner().run_next().await.unwrap());
    let job = s.env.job(job.id);
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let calls = s.env.f.llm.requests.lock().unwrap();
    // The Generator and its repair saw the same pick; the wrong skill was
    // refused and the right one accepted.
    let context = &calls[1].system[1].text;
    assert!(
        context.contains("Controllo a sorpresa: skill [stop] Abilità stop, probe: "),
        "{context}"
    );
    assert_eq!(calls[2].trace_label, "generator.repair");
    assert!(
        format!("{:?}", calls[2].messages).contains("surprise_check"),
        "{:?}",
        calls[2].messages
    );
    assert_eq!(calls.len(), 3);
}

#[tokio::test]
async fn a_surprise_skill_missing_from_the_tree_means_no_surprise_check_and_the_job_succeeds() {
    let plan = super::generation::with_skill_keys(plan_json(), &["stop", "stop", "tempo", "iso"]);
    let mut s = start_with(vec![
        say(&plan.to_string()),
        say(&socratic_doc(Some("stop")).to_string()),
    ])
    .await;
    // The picker reads another map than the brief does, as when the map
    // changes between the pick and the brief: its only candidates are skills
    // the topic's tree does not have.
    let other = Arc::new(crate::fakes::MemRepo::default());
    let title = domain::TopicTitle::parse("Fotografia").unwrap();
    let draft = |k: &str| domain::SkillDraft {
        key: k.into(),
        name: format!("Abilità {k}"),
        description: "d".into(),
    };
    let ghost =
        domain::SkillTree::flat(&title, ["g1", "g2", "g3", "g4"].map(draft).to_vec()).unwrap();
    other.0.lock().unwrap().topics = s.env.f.repo.0.lock().unwrap().topics.clone();
    other
        .replace_tree(USER, s.env.f.topic, ghost.branches())
        .await
        .unwrap();
    for mut skill in ghost.branches().iter().flat_map(|b| b.skills.clone()) {
        skill.level = SkillLevel::new(2).unwrap();
        skill.peak_level = skill.level;
        other
            .update_skill(USER, s.env.f.topic, &skill)
            .await
            .unwrap();
    }
    let checks = Arc::new(crate::SurpriseChecks::new(
        other.clone(),
        other,
        s.env.skill_evidence(),
        s.env.f.clock.clone(),
    ));
    // The picker does choose a ghost skill for this topic: the "none" below
    // comes from the skill being gone, not from the picker finding nothing.
    let topic = s.env.f.repo.0.lock().unwrap().topics[0].clone();
    let picked = checks
        .pick_for_lesson(USER, &topic)
        .await
        .unwrap()
        .expect("the picker finds a candidate");
    assert!(picked.skill_key.as_str().starts_with('g'), "{picked:?}");
    s.env.surprise = Some(checks);
    let StartOutcome::Lesson(job) = s.go(lesson_action()).await.unwrap() else {
        panic!("a lesson start must answer with a job");
    };
    assert!(s.env.runner().run_next().await.unwrap());
    let job = s.env.job(job.id);
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let calls = s.env.f.llm.requests.lock().unwrap();
    let context = &calls[1].system[1].text;
    assert!(
        context.contains("Controllo a sorpresa: nessuno."),
        "{context}"
    );
}

#[tokio::test]
async fn a_diagnostic_reaches_the_generator_with_its_kind_and_is_stored_with_it() {
    let plan = super::generation::with_skill_keys(plan_json(), &["stop", "stop", "tempo", "iso"]);
    let doc = diagnostic_doc(&["stop", "tempo", "diaframma", "iso"]);
    let s = start_with(vec![say(&plan.to_string()), say(&doc.to_string())]).await;
    s.levels(0).await;
    s.set_branch(BranchStatus::NotStarted).await;
    let StartOutcome::Lesson(job) = s
        .go(action(NextStepKind::Diagnostic, Some("main"), None))
        .await
        .unwrap()
    else {
        panic!("a lesson start must answer with a job");
    };
    assert!(s.env.runner().run_next().await.unwrap());
    let job = s.env.job(job.id);
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let Some(JobResult::LessonGeneration { lesson_id, .. }) = job.result else {
        panic!("no lesson in {job:?}");
    };
    let lesson = s.env.lesson(lesson_id);
    assert_eq!(lesson.kind, domain::LessonKind::Diagnostic);
    assert_eq!(lesson.branch_key, Some(key("main")));
    assert_eq!(
        lesson.skill_keys,
        ["stop", "tempo", "diaframma", "iso"].map(key).to_vec()
    );
    let context = s.env.f.llm.requests.lock().unwrap()[1].system[1]
        .text
        .clone();
    assert!(
        context.contains("\n\n## Tipo di lezione\nTipo: diagnostic\nRamo: [main]"),
        "{context}"
    );
    let step = s.steps.next(USER, s.env.f.topic).await.unwrap();
    assert_eq!(
        (step.kind, step.lesson_id),
        (NextStepKind::Diagnostic, Some(lesson_id))
    );
}

#[tokio::test]
async fn a_diagnostic_question_written_as_optional_is_stored_as_required() {
    let plan = super::generation::with_skill_keys(plan_json(), &["stop", "stop", "tempo", "iso"]);
    let mut doc = diagnostic_doc(&["stop", "tempo", "diaframma", "iso"]);
    for b in doc["blocks"].as_array_mut().unwrap() {
        if b["type"] == "open_answer" {
            b["required"] = serde_json::json!(false);
        }
    }
    let s = start_with(vec![say(&plan.to_string()), say(&doc.to_string())]).await;
    s.levels(0).await;
    s.set_branch(BranchStatus::NotStarted).await;
    let StartOutcome::Lesson(job) = s
        .go(action(NextStepKind::Diagnostic, Some("main"), None))
        .await
        .unwrap()
    else {
        panic!("a lesson start must answer with a job");
    };
    assert!(s.env.runner().run_next().await.unwrap());
    let job = s.env.job(job.id);
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert!(matches!(
        job.result,
        Some(JobResult::LessonGeneration { .. })
    ));
    let stored = s.env.f.repo.0.lock().unwrap().lessons[0].document.clone();
    let questions: Vec<_> = stored["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|b| b["type"] == "open_answer")
        .collect();
    assert!(!questions.is_empty());
    assert!(questions.iter().all(|b| b["required"] == true));
}

#[tokio::test]
async fn the_final_assessment_gets_the_weakest_skill_of_each_branch() {
    let plan = super::generation::with_skill_keys(plan_json(), &["stop", "stop", "tempo", "iso"]);
    // The document is not a valid assessment: only the Generator's context
    // is read.
    let bad = lesson_doc().to_string();
    let s = start_with(vec![
        say(&plan.to_string()),
        say(&bad),
        say(&bad),
        say(&bad),
    ])
    .await;
    s.levels(4).await;
    // Lowest level wins, the first by position on a tie: tempo.
    let branches = s.env.f.repo.branches(USER, s.env.f.topic).await.unwrap();
    for mut skill in branches.into_iter().flat_map(|b| b.skills) {
        if ["stop", "iso"].contains(&skill.key.as_str()) {
            skill.level = SkillLevel::new(5).unwrap();
            skill.peak_level = skill.level;
            s.env
                .f
                .repo
                .update_skill(USER, s.env.f.topic, &skill)
                .await
                .unwrap();
        }
    }
    s.set_branch(BranchStatus::Passed).await;
    s.go(action(NextStepKind::FinalAssessment, None, None))
        .await
        .unwrap();
    assert!(s.env.runner().run_next().await.unwrap());
    let calls = s.env.f.llm.requests.lock().unwrap();
    let context = &calls[1].system[1].text;
    assert!(context.contains("Tipo: final_assessment"), "{context}");
    assert!(
        context.contains("- Ramo [main] Fotografia: [tempo] Abilità tempo:"),
        "{context}"
    );
}

#[tokio::test]
async fn a_standard_topic_with_a_tree_gets_the_skill_rules() {
    let plan = super::generation::with_skill_keys(plan_json(), &["stop", "stop", "tempo", "iso"]);
    // `lesson_doc()`'s exercises name no skill.
    let bad = lesson_doc().to_string();
    let s = start_with(vec![
        say(&plan.to_string()),
        say(&bad),
        say(&bad),
        say(&bad),
    ])
    .await;
    s.standard();
    let job = s
        .env
        .lessons()
        .request_generation(USER, s.env.f.topic)
        .await
        .unwrap();
    assert!(s.env.runner().run_next().await.unwrap());
    let job = s.env.job(job.id);
    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(job.error.unwrap().code, domain::JobErrorCode::InvalidOutput);
    let calls = s.env.f.llm.requests.lock().unwrap();
    assert!(
        format!("{:?}", calls[2].messages).contains("skill_missing"),
        "{:?}",
        calls[2].messages
    );
}

#[tokio::test]
async fn a_lesson_requested_outside_start_takes_the_lesson_steps_branch() {
    let s = start().await;
    let lessons = s.env.lessons().with_next_step(s.steps.clone());
    let job = lessons
        .request_generation_on_path(USER, s.env.f.topic)
        .await
        .unwrap();
    assert_eq!(
        Start::spec_of(&job),
        (domain::LessonKind::Lesson, Some("main".to_owned()))
    );
    // Not a lesson step: branchless, as before.
    let s = start().await;
    s.set_branch(BranchStatus::NotStarted).await;
    let lessons = s.env.lessons().with_next_step(s.steps.clone());
    let job = lessons
        .request_generation_on_path(USER, s.env.f.topic)
        .await
        .unwrap();
    assert_eq!(Start::spec_of(&job), (domain::LessonKind::Lesson, None));
}

#[tokio::test]
async fn a_standard_final_assessment_in_progress_is_a_conflict() {
    let s = start().await;
    s.standard();
    s.levels(4).await;
    s.env
        .store_open_lesson(domain::LessonKind::FinalAssessment, None)
        .await;
    let e = s
        .refusal(action(
            NextStepKind::FinalAssessment,
            None,
            Some(CheckVia::Lesson),
        ))
        .await;
    assert!(is_conflict(&e, ConflictReason::StepInProgress), "{e:?}");
    assert_eq!(s.jobs_of_generation(), 0);
}

impl Start {
    /// A finished assessment lesson with a stored result that ended `ended`.
    async fn assessment_result(
        &self,
        kind: domain::LessonKind,
        status: domain::AssessmentStatus,
        ended: time::OffsetDateTime,
    ) {
        let branch = (kind == domain::LessonKind::BranchAssessment).then_some("main");
        let lesson = self.env.store_open_lesson(kind, branch).await;
        self.env
            .f
            .repo
            .0
            .lock()
            .unwrap()
            .lessons
            .last_mut()
            .unwrap()
            .lesson
            .status = domain::LessonStatus::Completed;
        let result = domain::AssessmentResult {
            status,
            failed_skill_keys: vec![],
            integrated_passed: None,
        };
        assert!(
            LessonRepository::set_assessment_result(&*self.env.f.repo, lesson.id, &result, ended)
                .await
                .unwrap()
        );
    }
}

#[tokio::test]
async fn a_branch_assessment_is_refused_in_its_cooldown_and_accepted_at_exactly_24_hours() {
    let s = start().await;
    s.levels(4).await;
    let now = datetime!(2026-11-30 10:00:00 UTC);
    s.env.f.clock.set(now);
    s.assessment_result(
        domain::LessonKind::BranchAssessment,
        domain::AssessmentStatus::Failed,
        now - time::Duration::hours(23) - time::Duration::minutes(59),
    )
    .await;
    let e = s
        .refusal(action(
            NextStepKind::BranchAssessment,
            Some("main"),
            Some(CheckVia::Lesson),
        ))
        .await;
    assert!(is_conflict(&e, ConflictReason::NotNextStep), "{e:?}");

    s.env.f.clock.set(now + time::Duration::minutes(1));
    let started = s
        .starter
        .start(
            USER,
            s.env.f.topic,
            action(
                NextStepKind::BranchAssessment,
                Some("main"),
                Some(CheckVia::Lesson),
            ),
        )
        .await;
    assert!(started.is_ok(), "{started:?}");
}

#[tokio::test]
async fn a_standard_final_assessment_is_refused_in_its_cooldown_and_accepted_at_exactly_24_hours() {
    let s = start().await;
    s.standard();
    s.levels(4).await;
    let now = datetime!(2026-11-30 10:00:00 UTC);
    s.env.f.clock.set(now);
    s.assessment_result(
        domain::LessonKind::FinalAssessment,
        domain::AssessmentStatus::Failed,
        now - time::Duration::hours(2),
    )
    .await;
    let final_action = || action(NextStepKind::FinalAssessment, None, Some(CheckVia::Lesson));
    let e = s.refusal(final_action()).await;
    assert!(is_conflict(&e, ConflictReason::AssessmentLocked), "{e:?}");

    s.env.f.clock.set(now + time::Duration::hours(22));
    let started = s.starter.start(USER, s.env.f.topic, final_action()).await;
    assert!(started.is_ok(), "{started:?}");
}

#[tokio::test]
async fn check_3_does_not_apply_to_a_lesson_start_in_socratic_mode() {
    // Skills below target: a chat start is `assessment_locked` (check 3), but
    // a lesson or no-via start is refused by check 4 as before.
    let s = start().await;
    for via in [Some(CheckVia::Lesson), None] {
        for (kind, branch) in [
            (NextStepKind::BranchAssessment, Some("main")),
            (NextStepKind::FinalAssessment, None),
        ] {
            let e = s.refusal(action(kind, branch, via)).await;
            assert!(is_conflict(&e, ConflictReason::NotNextStep), "{e:?}");
        }
    }
    assert_eq!(s.jobs_of_generation(), 0);
    assert_eq!(s.stored_sessions().len(), 0);
}

// ------------------------------------------------ the opening turn of a recheck

/// Skills.md §10: a recheck session opens with the Tutor's own turn.
mod recheck_opening {
    use super::*;
    use domain::llm::{MessageRole as R, Part};
    use domain::{ChatMessage, ChatRepository, MessageId, MessageStatus};

    async fn start_with_chat(scripts: Vec<Vec<Step>>) -> Start {
        let mut s = start_with(scripts).await;
        let chat = chat_with(&s, crate::fakes::owner_keys());
        s.starter = s.starter.with_chat(chat);
        s
    }

    /// A chat over the fixture's storage and fake model, with these keys.
    fn chat_with(s: &Start, keys: Arc<crate::LlmKeys>) -> Arc<crate::ChatService> {
        let f = &s.env.f;
        Arc::new(crate::ChatService::new(
            f.repo.clone(),
            f.repo.clone(),
            f.repo.clone(),
            f.repo.clone(),
            f.events.clone(),
            f.llm.clone(),
            crate::TutorPrompts::embedded(),
            f.clock.clone(),
            Arc::new(SeqIds::default()),
            keys,
            crate::ChatSettings::default(),
        ))
    }

    impl Start {
        fn messages(&self) -> Vec<ChatMessage> {
            self.env.f.repo.0.lock().unwrap().messages.clone()
        }
    }

    #[tokio::test]
    async fn a_created_recheck_stores_one_assistant_message_of_the_session() {
        let s = start_with_chat(vec![vec![Step::Delta("Una domanda.")]]).await;
        s.due_recheck().await;
        let StartOutcome::Chat(session) = s.go(recheck_chat()).await.unwrap() else {
            panic!("a chat start must answer with a session");
        };
        // Stored before `start` returned.
        let messages = s.messages();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].role, domain::MessageRole::Assistant);
        assert_eq!(messages[0].session_id, Some(session.id));
        s.env
            .f
            .wait_status(messages[0].id, MessageStatus::Complete)
            .await;
        // The model was asked with the kickoff as its only (last) user turn.
        let requests = s.env.f.requests();
        let last = requests[0].messages.last().unwrap();
        assert_eq!(last.role, R::User);
        let Part::Text(text) = &last.parts[0] else {
            panic!("text kickoff");
        };
        assert_eq!(text, crate::TutorPrompts::embedded().opening.trim());
        assert_eq!(s.last_via(), Some(CheckVia::Chat));
    }

    #[tokio::test]
    async fn a_resume_and_a_second_press_write_no_message() {
        let s = start_with_chat(vec![vec![Step::Delta("Una domanda.")]]).await;
        s.due_recheck().await;
        let StartOutcome::Chat(session) = s.go(recheck_chat()).await.unwrap() else {
            panic!("a chat start must answer with a session");
        };
        s.env
            .f
            .wait_status(s.messages()[0].id, MessageStatus::Complete)
            .await;
        let StartOutcome::ChatResumed(again) = s.go(recheck_chat()).await.unwrap() else {
            panic!("the same press resumes");
        };
        assert_eq!(again.id, session.id);
        assert_eq!(s.messages().len(), 1);
    }

    #[tokio::test]
    async fn without_a_key_nothing_is_written() {
        let s = start_with_chat(vec![]).await;
        let no_key = chat_with(
            &s,
            Arc::new(crate::LlmKeys::new(
                crate::fakes::MemUsers::with_owner(),
                Arc::new(crate::fakes::FakeCipher),
            )),
        );
        let mut s = s;
        s.starter = s.starter.with_chat(no_key);
        s.due_recheck().await;
        assert!(matches!(
            s.refusal(recheck_chat()).await,
            AppError::LlmKeyMissing
        ));
        assert!(s.stored_sessions().is_empty());
        assert!(s.messages().is_empty());
        assert_eq!(s.last_via(), None);
    }

    #[tokio::test]
    async fn an_active_turn_refuses_the_start_and_writes_nothing() {
        let s = start_with_chat(vec![]).await;
        s.due_recheck().await;
        let at = domain::Clock::now(s.env.f.clock.as_ref());
        let user = ChatMessage::user(
            MessageId::new(Uuid::from_u128(0xb1)),
            s.env.f.topic,
            domain::MessageText::parse("ciao").unwrap(),
            at,
        );
        let streaming = ChatMessage::assistant_streaming(
            MessageId::new(Uuid::from_u128(0xb2)),
            s.env.f.topic,
            at,
        );
        s.env.f.repo.insert_turn(&user, &streaming).await.unwrap();
        assert!(is_conflict(
            &s.refusal(recheck_chat()).await,
            ConflictReason::TurnInProgress
        ));
        assert!(s.stored_sessions().is_empty());
        assert_eq!(s.messages().len(), 2);
        assert_eq!(s.last_via(), None);
    }

    #[tokio::test]
    async fn another_open_exam_session_is_session_active_before_the_key_check() {
        let s = start_with(vec![]).await;
        let no_key = chat_with(
            &s,
            Arc::new(crate::LlmKeys::new(
                crate::fakes::MemUsers::with_owner(),
                Arc::new(crate::fakes::FakeCipher),
            )),
        );
        let mut s = s;
        s.starter = s.starter.with_chat(no_key);
        s.set_branch(BranchStatus::NotStarted).await;
        s.go(diagnostic_chat()).await.unwrap();
        s.due_recheck().await;
        assert!(is_conflict(
            &s.refusal(recheck_chat()).await,
            ConflictReason::SessionActive
        ));
        assert_eq!(s.stored_sessions().len(), 1);
    }

    /// An unanswered message of the person (its reply failed) is not dropped:
    /// it shares the one user turn with the kickoff, and surprise.md tells the
    /// Tutor to postpone it and ask the question.
    #[tokio::test]
    async fn an_unanswered_message_merges_with_the_kickoff_into_one_user_turn() {
        let s = start_with_chat(vec![vec![Step::Delta("Una domanda.")]]).await;
        s.due_recheck().await;
        let at = domain::Clock::now(s.env.f.clock.as_ref());
        let user = ChatMessage::user(
            MessageId::new(Uuid::from_u128(0xc1)),
            s.env.f.topic,
            domain::MessageText::parse("ciao").unwrap(),
            at,
        );
        let mut failed = ChatMessage::assistant_streaming(
            MessageId::new(Uuid::from_u128(0xc2)),
            s.env.f.topic,
            at,
        );
        s.env.f.repo.insert_turn(&user, &failed).await.unwrap();
        failed
            .fail(
                domain::MessageError::from_code(
                    domain::ChatErrorCode::Internal,
                    domain::ContentLanguage::default(),
                ),
                at,
            )
            .unwrap();
        s.env.f.repo.save(&failed).await.unwrap();
        // Later, as in production: messages of one millisecond would tie on
        // `created_at` and fall back to the (random) id order.
        s.env.f.clock.set(at + time::Duration::seconds(10));
        s.go(recheck_chat()).await.unwrap();
        let opener = s.messages().pop().unwrap();
        s.env
            .f
            .wait_status(opener.id, MessageStatus::Complete)
            .await;
        let requests = s.env.f.requests();
        let users: Vec<_> = requests[0]
            .messages
            .iter()
            .filter(|m| m.role == R::User)
            .collect();
        assert_eq!(users.len(), 1, "one merged user turn");
        let texts: Vec<_> = users[0]
            .parts
            .iter()
            .map(|p| match p {
                Part::Text(t) => t.clone(),
                other => panic!("{other:?}"),
            })
            .collect();
        let all = texts.join("\n");
        assert!(all.contains("ciao"), "{all}");
        assert!(
            all.contains(crate::TutorPrompts::embedded().opening.trim()),
            "{all}"
        );
    }

    #[tokio::test]
    async fn a_failed_opener_abandons_the_new_session_without_an_outcome() {
        let s = start_with_chat(vec![]).await;
        s.due_recheck().await;
        s.env.f.repo.0.lock().unwrap().fail_message_inserts = 1;
        assert!(matches!(
            s.refusal(recheck_chat()).await,
            AppError::Storage(_)
        ));
        let sessions = s.stored_sessions();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].status, domain::TutorSessionStatus::Abandoned);
        assert_eq!(sessions[0].result, None);
        assert!(s.messages().is_empty());
        assert!(
            s.stored_slots()
                .iter()
                .all(|slot| slot.status == domain::SlotStatus::Void)
        );
        assert_eq!(s.last_via(), None);
    }

    #[tokio::test]
    async fn a_diagnostic_start_writes_no_message_and_needs_no_key() {
        let s = start_with_chat(vec![]).await;
        s.set_branch(BranchStatus::NotStarted).await;
        s.go(diagnostic_chat()).await.unwrap();
        assert!(s.messages().is_empty());
    }
}
