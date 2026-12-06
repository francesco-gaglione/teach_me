use std::sync::Arc;

use domain::{
    BranchStatus, CheckVia, GeneratedLesson, Job, JobId, JobKind, JobRepository, LessonId,
    LessonMeta, LessonRepository, NextStepKind, NextStepReason, SkillDraft, SkillKey, SkillLevel,
    SkillRepository, SkillStatus, SkillTree, SkillsStamps, SkillsState, Topic, TopicId, TopicMode,
    TopicRepository, TopicTitle, UserId,
};
use time::macros::datetime;

use crate::error::{AppError, ConflictReason};
use crate::fakes::{MemRepo, RecordingEvents, SeqIds, TestClock};
use crate::review_tests::FakeReviews;
use crate::{NextStepService, TopicService, UpdateTopic};

const USER: UserId = UserId::OWNER;
const AT: time::OffsetDateTime = datetime!(2026-11-29 10:00:00 UTC);

struct Fixture {
    repo: Arc<MemRepo>,
    reviews: Arc<FakeReviews>,
    service: NextStepService,
    topics: TopicService,
    topic: TopicId,
}

async fn fixture() -> Fixture {
    let repo = Arc::new(MemRepo::default());
    let events = Arc::new(RecordingEvents::default());
    let clock = Arc::new(TestClock::new(AT));
    let ids = Arc::new(SeqIds::default());
    let topics = TopicService::new(
        repo.clone(),
        repo.clone(),
        repo.clone(),
        clock.clone(),
        ids.clone(),
        events.clone(),
    );
    let folder = crate::FolderService::new(repo.clone(), repo.clone(), events, clock.clone(), ids)
        .create(USER, Some("F"))
        .await
        .unwrap()
        .folder;
    let topic = topics
        .create(USER, folder.id, Some("Rust"))
        .await
        .unwrap()
        .id;
    let reviews = Arc::new(FakeReviews::default());
    let service = NextStepService::new(
        repo.clone(),
        repo.clone(),
        reviews.clone(),
        repo.clone(),
        repo.clone(),
        clock,
    );
    Fixture {
        repo,
        reviews,
        service,
        topics,
        topic,
    }
}

fn draft(key: &str) -> SkillDraft {
    SkillDraft {
        key: key.into(),
        name: format!("Skill {key}"),
        description: "d".into(),
    }
}

impl Fixture {
    async fn seed(&self, state: SkillsState) {
        let title = TopicTitle::parse("Rust").unwrap();
        let tree = SkillTree::flat(&title, ["a", "b", "c", "d"].map(draft).to_vec()).unwrap();
        self.repo
            .replace_tree(USER, self.topic, tree.branches())
            .await
            .unwrap();
        let stored = matches!(state, SkillsState::Proposed | SkillsState::Confirmed);
        let stamps = SkillsStamps {
            version: stored.then_some(1),
            proposed_at: stored.then_some(AT),
            confirmed_at: (state == SkillsState::Confirmed).then_some(AT),
        };
        assert!(
            self.repo
                .transition_skills_state(USER, self.topic, SkillsState::None, state, stamps, AT)
                .await
                .unwrap()
        );
    }

    async fn edit_skill(&self, key: &str, f: impl FnOnce(&mut domain::Skill)) {
        let mut skill = self
            .repo
            .branches(USER, self.topic)
            .await
            .unwrap()
            .into_iter()
            .flat_map(|b| b.skills)
            .find(|s| s.key.as_str() == key)
            .unwrap();
        f(&mut skill);
        self.repo
            .update_skill(USER, self.topic, &skill)
            .await
            .unwrap();
    }

    async fn topic(&self) -> Topic {
        TopicRepository::get(&*self.repo, USER, self.topic)
            .await
            .unwrap()
            .unwrap()
    }
}

#[tokio::test]
async fn standard_mode_is_unguided_and_reads_no_skills() {
    let f = fixture().await;
    f.topics
        .update(
            USER,
            f.topic,
            UpdateTopic {
                tutoring_mode: Some("standard".into()),
                ..UpdateTopic::default()
            },
        )
        .await
        .unwrap();
    let step = f.service.next(USER, f.topic).await.unwrap();
    assert_eq!(step.kind, NextStepKind::Unguided);
    assert_eq!(step.reason, NextStepReason::StandardMode);
    assert_eq!(step.via, []);
}

#[tokio::test]
async fn proposed_decomposition_asks_for_confirmation() {
    let f = fixture().await;
    f.seed(SkillsState::Proposed).await;
    let step = f.service.next(USER, f.topic).await.unwrap();
    assert_eq!(
        (step.kind, step.reason),
        (NextStepKind::ConfirmSkills, NextStepReason::SkillsToConfirm)
    );
}

#[tokio::test]
async fn a_topic_without_decomposition_waits_for_the_running_job() {
    let f = fixture().await;
    let job = Job::queued(
        JobId::new(uuid::Uuid::from_u128(77)),
        f.topic,
        JobKind::SkillDecomposition,
        AT,
    );
    JobRepository::insert(&*f.repo, &job).await.unwrap();
    let step = f.service.next(USER, f.topic).await.unwrap();
    assert_eq!(
        (step.kind, step.reason),
        (NextStepKind::Wait, NextStepReason::SkillsGenerating)
    );
    assert_eq!(step.job_id, Some(job.id));
    // A read: it does not move the state.
    assert_eq!(f.topic().await.skills_state, SkillsState::None);
}

#[tokio::test]
async fn new_branch_starts_with_a_diagnostic() {
    let f = fixture().await;
    f.seed(SkillsState::Confirmed).await;
    let step = f.service.next(USER, f.topic).await.unwrap();
    assert_eq!(
        (step.kind, step.reason),
        (NextStepKind::Diagnostic, NextStepReason::BranchStart)
    );
    assert_eq!(step.branch_key, Some(SkillKey::parse("main").unwrap()));
    assert_eq!(step.via.len(), 2);
}

#[tokio::test]
async fn estimated_skills_change_the_reason_of_the_diagnostic() {
    let f = fixture().await;
    f.seed(SkillsState::Confirmed).await;
    f.edit_skill("a", |s| {
        s.estimated = true;
        s.level = SkillLevel::new(2).unwrap();
    })
    .await;
    let step = f.service.next(USER, f.topic).await.unwrap();
    assert_eq!(
        (step.kind, step.reason),
        (NextStepKind::Diagnostic, NextStepReason::EstimatesToConfirm)
    );
}

#[tokio::test]
async fn diagnosed_branch_below_target_gets_a_lesson() {
    let f = fixture().await;
    f.seed(SkillsState::Confirmed).await;
    f.repo
        .set_branch_status(
            USER,
            f.topic,
            &SkillKey::parse("main").unwrap(),
            BranchStatus::Learning,
        )
        .await
        .unwrap();
    let step = f.service.next(USER, f.topic).await.unwrap();
    assert_eq!(
        (step.kind, step.reason),
        (NextStepKind::Lesson, NextStepReason::SkillsBelowTarget)
    );
    assert_eq!(step.via, &[domain::CheckVia::Lesson]);
}

#[tokio::test]
async fn a_lesson_generation_in_progress_makes_the_learner_wait() {
    let f = fixture().await;
    f.seed(SkillsState::Confirmed).await;
    let job = Job::queued(
        JobId::new(uuid::Uuid::from_u128(78)),
        f.topic,
        JobKind::LessonGeneration,
        AT,
    );
    JobRepository::insert(&*f.repo, &job).await.unwrap();
    let step = f.service.next(USER, f.topic).await.unwrap();
    assert_eq!(
        (step.kind, step.reason, step.job_id),
        (
            NextStepKind::Wait,
            NextStepReason::LessonGenerating,
            Some(job.id)
        )
    );
}

#[tokio::test]
async fn confirmed_topic_without_active_skills_has_no_next_step() {
    let f = fixture().await;
    f.seed(SkillsState::Confirmed).await;
    for key in ["a", "b", "c", "d"] {
        f.edit_skill(key, |s| s.status = SkillStatus::Retired).await;
    }
    let err = f.service.next(USER, f.topic).await.unwrap_err();
    assert!(matches!(
        err,
        AppError::Conflict(ConflictReason::NoActiveSkills)
    ));
}

#[tokio::test]
async fn another_users_topic_is_not_found() {
    let f = fixture().await;
    let other = UserId::new(uuid::Uuid::from_u128(999));
    let err = f.service.next(other, f.topic).await.unwrap_err();
    assert!(matches!(err, AppError::NotFound));
}

// ----------------------------------------------------------- more cases

fn job_id(n: u128) -> JobId {
    JobId::new(uuid::Uuid::from_u128(n))
}

impl Fixture {
    /// The branch is past its diagnosis and below target: a lesson step.
    async fn learning(&self) {
        self.seed(SkillsState::Confirmed).await;
        self.repo
            .set_branch_status(
                USER,
                self.topic,
                &SkillKey::parse("main").unwrap(),
                BranchStatus::Learning,
            )
            .await
            .unwrap();
    }

    async fn generation_job(&self, n: u128, succeed: bool) -> JobId {
        let mut job = Job::queued(job_id(n), self.topic, JobKind::LessonGeneration, AT);
        job.start(AT).unwrap();
        if succeed {
            job.succeed(
                domain::JobResult::LessonGeneration {
                    lesson_id: LessonId::new(uuid::Uuid::from_u128(n)),
                    lesson_number: 1,
                },
                AT,
            )
            .unwrap();
        } else {
            job.fail(
                domain::JobErrorCode::Internal,
                domain::ContentLanguage::En,
                AT,
            )
            .unwrap();
        }
        JobRepository::insert(&*self.repo, &job).await.unwrap();
        job.id
    }

    async fn unfinished_lesson(&self, job: JobId) -> LessonId {
        self.unfinished_lesson_as(
            job,
            domain::LessonKind::Lesson,
            Some(SkillKey::parse("main").unwrap()),
        )
        .await
    }

    async fn unfinished_lesson_as(
        &self,
        job: JobId,
        kind: domain::LessonKind,
        branch_key: Option<SkillKey>,
    ) -> LessonId {
        self.unfinished_lesson_with(job, kind, branch_key, vec![], serde_json::json!({}))
            .await
    }

    async fn unfinished_lesson_with(
        &self,
        job: JobId,
        kind: domain::LessonKind,
        branch_key: Option<SkillKey>,
        skill_keys: Vec<SkillKey>,
        document: serde_json::Value,
    ) -> LessonId {
        let id = LessonId::new(uuid::Uuid::from_u128(500 + job.as_uuid().as_u128()));
        let new = GeneratedLesson {
            quality_warnings: vec![],
            id,
            topic_id: self.topic,
            job_id: job,
            meta: LessonMeta {
                title: "L".into(),
                objective: "o".into(),
                estimated_minutes: 5,
                catalog_version: 1,
            },
            mission_version: 1,
            tutoring_mode: TopicMode::Socratic,
            kind,
            branch_key,
            skill_keys,
            document,
            plan: serde_json::json!({}),
            component_requests: vec![],
            created_at: AT,
        };
        LessonRepository::insert_generated(&*self.repo, &new)
            .await
            .unwrap();
        id
    }
}

#[tokio::test]
async fn an_unfinished_lesson_is_offered_to_resume() {
    let f = fixture().await;
    f.learning().await;
    let job = f.generation_job(80, true).await;
    let lesson = f.unfinished_lesson(job).await;
    let step = f.service.next(USER, f.topic).await.unwrap();
    assert_eq!(step.kind, NextStepKind::Lesson);
    assert_eq!(step.lesson_id, Some(lesson));
    assert_eq!(step.job_id, None);
}

#[tokio::test]
async fn an_open_lesson_of_another_branch_or_kind_is_not_offered() {
    let f = fixture().await;
    f.learning().await;
    let job = f.generation_job(82, true).await;
    f.unfinished_lesson_as(
        job,
        domain::LessonKind::Lesson,
        Some(SkillKey::parse("other").unwrap()),
    )
    .await;
    let job = f.generation_job(83, true).await;
    f.unfinished_lesson_as(
        job,
        domain::LessonKind::Diagnostic,
        Some(SkillKey::parse("main").unwrap()),
    )
    .await;
    let step = f.service.next(USER, f.topic).await.unwrap();
    assert_eq!(step.kind, NextStepKind::Lesson);
    // A lesson with no branch (generated before the branch was stored) is
    // not guessed onto a step either.
    let job = f.generation_job(84, true).await;
    f.unfinished_lesson_as(job, domain::LessonKind::Lesson, None)
        .await;
    assert_eq!(step.lesson_id, None);
    assert_eq!(f.service.next(USER, f.topic).await.unwrap().lesson_id, None);
}

#[tokio::test]
async fn a_branchless_open_lesson_takes_the_branch_of_its_skills() {
    let f = fixture().await;
    f.learning().await;
    let job = f.generation_job(85, true).await;
    let lesson = f
        .unfinished_lesson_with(
            job,
            domain::LessonKind::Lesson,
            None,
            vec![SkillKey::parse("a").unwrap()],
            serde_json::json!({}),
        )
        .await;
    let step = f.service.next(USER, f.topic).await.unwrap();
    assert_eq!(step.lesson_id, Some(lesson));
}

#[tokio::test]
async fn a_branchless_open_lesson_without_skill_keys_reads_the_skills_of_its_exercises() {
    let f = fixture().await;
    f.learning().await;
    let job = f.generation_job(86, true).await;
    let document = serde_json::json!({"blocks": [
        {"type": "open_answer", "id": "e1", "question": "q", "skill": "b"},
        {"type": "open_answer", "id": "e2", "question": "q", "skill": "c"},
    ]});
    let lesson = f
        .unfinished_lesson_with(job, domain::LessonKind::Lesson, None, vec![], document)
        .await;
    let step = f.service.next(USER, f.topic).await.unwrap();
    assert_eq!(step.lesson_id, Some(lesson));
}

#[tokio::test]
async fn a_branchless_open_lesson_with_skills_in_two_branches_stays_unmatched() {
    let f = fixture().await;
    let branch = |key: &str| domain::BranchDraft {
        key: key.into(),
        name: format!("Area {key}"),
        skills: ["x", "y", "z"]
            .map(|s| draft(&format!("{key}_{s}")))
            .to_vec(),
    };
    let tree = SkillTree::tree(vec![branch("own"), branch("trait")]).unwrap();
    f.repo
        .replace_tree(USER, f.topic, tree.branches())
        .await
        .unwrap();
    let stamps = SkillsStamps {
        version: Some(1),
        proposed_at: Some(AT),
        confirmed_at: Some(AT),
    };
    f.repo
        .transition_skills_state(
            USER,
            f.topic,
            SkillsState::None,
            SkillsState::Confirmed,
            stamps,
            AT,
        )
        .await
        .unwrap();
    for key in ["own", "trait"] {
        f.repo
            .set_branch_status(
                USER,
                f.topic,
                &SkillKey::parse(key).unwrap(),
                BranchStatus::Learning,
            )
            .await
            .unwrap();
    }
    let job = f.generation_job(87, true).await;
    f.unfinished_lesson_with(
        job,
        domain::LessonKind::Lesson,
        None,
        ["own_x", "trait_x"]
            .map(|k| SkillKey::parse(k).unwrap())
            .to_vec(),
        serde_json::json!({}),
    )
    .await;
    let step = f.service.next(USER, f.topic).await.unwrap();
    assert_eq!(step.kind, NextStepKind::Lesson);
    assert_eq!(step.lesson_id, None);
}

#[tokio::test]
async fn finished_or_failed_generation_jobs_do_not_make_the_learner_wait() {
    let f = fixture().await;
    f.learning().await;
    f.generation_job(81, true).await;
    assert_eq!(
        f.service.next(USER, f.topic).await.unwrap().kind,
        NextStepKind::Lesson
    );
    f.generation_job(82, false).await;
    let step = f.service.next(USER, f.topic).await.unwrap();
    assert_eq!(step.kind, NextStepKind::Lesson);
}

#[tokio::test]
async fn no_active_skills_wins_over_due_reviews() {
    let f = fixture().await;
    f.seed(SkillsState::Confirmed).await;
    for key in ["a", "b", "c", "d"] {
        f.edit_skill(key, |s| s.status = SkillStatus::Retired).await;
    }
    f.reviews.add_card(f.topic, AT - time::Duration::hours(1));
    let err = f.service.next(USER, f.topic).await.unwrap_err();
    assert!(matches!(
        err,
        AppError::Conflict(ConflictReason::NoActiveSkills)
    ));
    // The reusable entry point agrees.
    assert!(f.service.compute(USER, f.topic).await.is_err());
}

#[tokio::test]
async fn due_reviews_count_only_this_topic() {
    let f = fixture().await;
    f.learning().await;
    let past = AT - time::Duration::hours(1);
    f.reviews.add_card(f.topic, past);
    f.reviews.add_card(f.topic, past);
    f.reviews.add_card(f.topic, AT + time::Duration::days(1)); // not due
    f.reviews
        .add_card(TopicId::new(uuid::Uuid::from_u128(9999)), past); // other topic
    let step = f.service.next(USER, f.topic).await.unwrap();
    assert_eq!(
        (step.kind, step.reason, step.due_count),
        (NextStepKind::Reviews, NextStepReason::ReviewsDue, Some(2))
    );
}

#[tokio::test]
async fn a_recheck_past_its_date_is_the_next_step() {
    let f = fixture().await;
    f.learning().await;
    f.edit_skill("b", |s| {
        s.recheck_due_at = Some(AT - time::Duration::hours(2));
    })
    .await;
    let step = f.service.next(USER, f.topic).await.unwrap();
    assert_eq!(
        (step.kind, step.reason),
        (NextStepKind::Recheck, NextStepReason::RecheckDue)
    );
    assert_eq!(step.skill_key, Some(SkillKey::parse("b").unwrap()));
    assert_eq!(step.via, &[CheckVia::Chat]);
}

#[tokio::test]
async fn default_via_is_filled_only_when_the_step_offers_it() {
    let f = fixture().await;
    f.seed(SkillsState::Confirmed).await;
    TopicRepository::update_last_check_via(&*f.repo, USER, f.topic, CheckVia::Chat)
        .await
        .unwrap();
    // Diagnostic offers chat and lesson: the last choice is kept.
    let step = f.service.next(USER, f.topic).await.unwrap();
    assert_eq!(step.kind, NextStepKind::Diagnostic);
    assert_eq!(step.default_via, Some(CheckVia::Chat));
    // A lesson step offers only the lesson: chat is not a default there.
    f.repo
        .set_branch_status(
            USER,
            f.topic,
            &SkillKey::parse("main").unwrap(),
            BranchStatus::Learning,
        )
        .await
        .unwrap();
    let step = f.service.next(USER, f.topic).await.unwrap();
    assert_eq!(step.kind, NextStepKind::Lesson);
    assert_eq!(step.default_via, None);
}

// ----------------------------------------------------- stored assessments

impl Fixture {
    async fn all_at_target(&self) {
        for k in ["a", "b", "c", "d"] {
            self.edit_skill(k, |s| s.level = SkillLevel::new(4).unwrap())
                .await;
        }
    }

    /// A finished failed assessment of `kind` that ended at `ended`.
    async fn failed(&self, n: u128, kind: domain::LessonKind, ended: time::OffsetDateTime) {
        let branch = (kind == domain::LessonKind::BranchAssessment)
            .then(|| SkillKey::parse("main").unwrap());
        let id = self.unfinished_lesson_as(job_id(n), kind, branch).await;
        self.repo
            .0
            .lock()
            .unwrap()
            .lessons
            .last_mut()
            .unwrap()
            .lesson
            .status = domain::LessonStatus::Completed;
        let result = domain::AssessmentResult {
            status: domain::AssessmentStatus::Failed,
            failed_skill_keys: vec![],
            integrated_passed: None,
        };
        assert!(
            LessonRepository::set_assessment_result(&*self.repo, id, &result, ended)
                .await
                .unwrap()
        );
    }
}

#[tokio::test]
async fn a_failed_branch_assessment_makes_the_learner_wait_until_exactly_24_hours() {
    let f = fixture().await;
    f.learning().await;
    f.all_at_target().await;
    let ended = AT - time::Duration::hours(23);
    f.failed(1, domain::LessonKind::BranchAssessment, ended)
        .await;
    let step = f.service.next(USER, f.topic).await.unwrap();
    assert_eq!(
        (step.kind, step.reason, step.available_at),
        (
            NextStepKind::Wait,
            NextStepReason::AssessmentCooldown,
            Some(ended + time::Duration::hours(24))
        )
    );
    assert_eq!(step.branch_key, Some(SkillKey::parse("main").unwrap()));

    // 24 hours after the end: available again.
    let f = fixture().await;
    f.learning().await;
    f.all_at_target().await;
    f.failed(
        1,
        domain::LessonKind::BranchAssessment,
        AT - time::Duration::hours(24),
    )
    .await;
    let step = f.service.next(USER, f.topic).await.unwrap();
    assert_eq!(
        (step.kind, step.reason),
        (NextStepKind::BranchAssessment, NextStepReason::BranchReady)
    );
}

#[tokio::test]
async fn a_failed_final_assessment_does_not_block_nor_is_blocked_by_a_branch_failure() {
    let f = fixture().await;
    f.learning().await;
    f.all_at_target().await;
    f.repo
        .set_branch_status(
            USER,
            f.topic,
            &SkillKey::parse("main").unwrap(),
            BranchStatus::Passed,
        )
        .await
        .unwrap();
    // The final assessment failed an hour ago: wait. A branch failure is another scope.
    f.failed(
        1,
        domain::LessonKind::FinalAssessment,
        AT - time::Duration::hours(1),
    )
    .await;
    let step = f.service.next(USER, f.topic).await.unwrap();
    assert_eq!(
        (step.kind, step.reason, step.available_at),
        (
            NextStepKind::Wait,
            NextStepReason::AssessmentCooldown,
            Some(AT + time::Duration::hours(23))
        )
    );
}

#[tokio::test]
async fn a_passed_branch_whose_skill_is_demoted_gets_a_lesson_not_a_diagnostic() {
    let f = fixture().await;
    f.learning().await;
    f.all_at_target().await;
    f.repo
        .set_branch_status(
            USER,
            f.topic,
            &SkillKey::parse("main").unwrap(),
            BranchStatus::Passed,
        )
        .await
        .unwrap();
    f.edit_skill("b", |s| s.level = SkillLevel::new(3).unwrap())
        .await;
    let step = f.service.next(USER, f.topic).await.unwrap();
    assert_eq!(
        (step.kind, step.reason),
        (NextStepKind::Lesson, NextStepReason::SkillsBelowTarget)
    );
    let branch = f.repo.branches(USER, f.topic).await.unwrap().remove(0);
    assert_eq!(branch.status, BranchStatus::Passed);
}
