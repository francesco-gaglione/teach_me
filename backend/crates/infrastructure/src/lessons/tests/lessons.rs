use super::*;

// ------------------------------------------------------------ lessons

#[tokio::test]
async fn lessons_are_numbered_per_topic_and_round_trip() {
    let env = env().await;
    let one = lesson(&env, 1).await;
    let two = lesson(&env, 2).await;
    assert_eq!((one.number, two.number), (1, 2));
    assert_eq!(one.status, LessonStatus::NotStarted);
    assert_eq!(
        (
            one.mission_version,
            one.catalog_version,
            one.estimated_minutes
        ),
        (2, 1, 8)
    );

    let stored = env
        .lessons
        .get(domain::UserId::OWNER, two.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.lesson, two);
    assert_eq!(stored.document, document());
    assert_eq!(stored.plan, json!({"objective": "Saper compensare."}));
    assert!(
        env.lessons
            .get(domain::UserId::OWNER, LessonId::new(uid(9)))
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        env.lessons
            .by_generation_job(JobId::new(uid(0x201)))
            .await
            .unwrap(),
        Some(one.clone())
    );
    let requests = env.lessons.component_requests(one.id).await.unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        (requests[0].wanted.as_str(), &requests[0].fallback),
        ("slider", &json!([{"id": "f"}]))
    );
}

#[tokio::test]
async fn lessons_list_newest_first_with_a_keyset_cursor() {
    let env = env().await;
    for n in 1..=3 {
        lesson(&env, n).await;
    }
    let first = env.lessons.list(env.topic, None, 2).await.unwrap();
    assert_eq!(first.iter().map(|l| l.number).collect::<Vec<_>>(), [3, 2]);
    let next = env
        .lessons
        .list(env.topic, Some(LessonCursor { number: 2 }), 2)
        .await
        .unwrap();
    assert_eq!(next.iter().map(|l| l.number).collect::<Vec<_>>(), [1]);
    let all = env.lessons.all_in_topic(env.topic).await.unwrap();
    assert_eq!(all.iter().map(|l| l.number).collect::<Vec<_>>(), [1, 2, 3]);
}

#[tokio::test]
async fn saving_a_lesson_is_atomic_and_idempotent_per_job() {
    let env = env().await;
    lesson(&env, 1).await;
    // The same generation job cannot save a second lesson.
    let mut again = generated(&env, 2);
    again.job_id = JobId::new(uid(0x201));
    assert!(matches!(
        env.lessons.insert_generated(&again).await,
        Err(RepositoryError::Conflict)
    ));
    // A request that cannot be stored takes the lesson down with it.
    let mut broken = generated(&env, 3);
    broken.component_requests[0].topic_id = TopicId::new(uid(0x999));
    assert!(env.lessons.insert_generated(&broken).await.is_err());
    let all = env.lessons.all_in_topic(env.topic).await.unwrap();
    assert_eq!(all.len(), 1, "no half-saved lesson");
    assert!(
        env.lessons
            .by_generation_job(JobId::new(uid(0x203)))
            .await
            .unwrap()
            .is_none()
    );
    // The numbering has no hole after the failure.
    assert_eq!(lesson(&env, 4).await.number, 2);
    // A missing topic is a missing parent.
    let mut orphan = generated(&env, 5);
    orphan.topic_id = TopicId::new(uid(0x998));
    orphan.component_requests.clear();
    assert!(matches!(
        env.lessons.insert_generated(&orphan).await,
        Err(RepositoryError::MissingParent)
    ));
}

#[tokio::test]
async fn completing_stores_the_lesson_state_and_the_job_together() {
    let env = env().await;
    let one = lesson(&env, 1).await;
    let two = lesson(&env, 2).await;
    let job = |n: u128, l: &Lesson| {
        Job::queued_for_lesson(
            JobId::new(uid(0x500 + n)),
            env.topic,
            l.id,
            JobKind::LessonCompletion,
            T0,
        )
    };

    // A job that cannot be stored (its id is taken) leaves the lesson open.
    env.jobs
        .insert(&Job::queued(
            JobId::new(uid(0x501)),
            env.topic,
            JobKind::Research,
            T0,
        ))
        .await
        .unwrap();
    assert!(
        env.lessons
            .complete(one.id, T0, &job(1, &one))
            .await
            .is_err()
    );
    assert_eq!(
        env.lessons
            .get(domain::UserId::OWNER, one.id)
            .await
            .unwrap()
            .unwrap()
            .lesson
            .status,
        LessonStatus::NotStarted
    );

    let done = env
        .lessons
        .complete(one.id, T0, &job(2, &one))
        .await
        .unwrap();
    assert_eq!(
        (done.status, done.completed_at),
        (LessonStatus::Completed, Some(T0))
    );
    let stored = env
        .jobs
        .get(domain::UserId::OWNER, env.topic, JobId::new(uid(0x502)))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (stored.lesson_id, stored.kind, stored.status),
        (Some(one.id), JobKind::LessonCompletion, JobStatus::Queued)
    );

    assert!(matches!(
        env.lessons.complete(one.id, T0, &job(3, &one)).await,
        Err(RepositoryError::Conflict)
    ));
    // Another lesson may be completing at the same time.
    env.lessons
        .complete(two.id, T0, &job(4, &two))
        .await
        .unwrap();
    assert!(matches!(
        env.lessons
            .complete(LessonId::new(uid(0x9)), T0, &job(5, &one))
            .await,
        Err(RepositoryError::NotFound)
    ));
}

#[tokio::test]
async fn the_one_active_job_rule_is_per_topic_except_for_completions() {
    let env = env().await;
    let one = lesson(&env, 1).await;
    let queued = |n: u128, kind: JobKind, lesson: Option<LessonId>| match lesson {
        Some(l) => Job::queued_for_lesson(JobId::new(uid(0x600 + n)), env.topic, l, kind, T0),
        None => Job::queued(JobId::new(uid(0x600 + n)), env.topic, kind, T0),
    };
    env.jobs
        .insert(&queued(1, JobKind::LessonGeneration, None))
        .await
        .unwrap();
    assert!(matches!(
        env.jobs
            .insert(&queued(2, JobKind::LessonGeneration, None))
            .await,
        Err(RepositoryError::Conflict)
    ));
    env.jobs
        .insert(&queued(3, JobKind::Research, None))
        .await
        .unwrap();
    env.jobs
        .insert(&queued(4, JobKind::LessonCompletion, Some(one.id)))
        .await
        .unwrap();
    assert!(matches!(
        env.jobs
            .insert(&queued(5, JobKind::LessonCompletion, Some(one.id)))
            .await,
        Err(RepositoryError::Conflict)
    ));
    let two = lesson(&env, 2).await;
    env.jobs
        .insert(&queued(6, JobKind::LessonCompletion, Some(two.id)))
        .await
        .unwrap();
}

#[tokio::test]
async fn lesson_job_results_survive_the_round_trip() {
    let env = env().await;
    let one = lesson(&env, 1).await;
    let mut generation = Job::queued(
        JobId::new(uid(0x700)),
        env.topic,
        JobKind::LessonGeneration,
        T0,
    );
    env.jobs.insert(&generation).await.unwrap();
    generation.start(T0).unwrap();
    env.jobs
        .update(&generation, JobStatus::Queued)
        .await
        .unwrap();
    generation
        .succeed(
            JobResult::LessonGeneration {
                lesson_id: one.id,
                lesson_number: 1,
            },
            T0,
        )
        .unwrap();
    env.jobs
        .update(&generation, JobStatus::Running)
        .await
        .unwrap();
    assert_eq!(
        env.jobs
            .get(domain::UserId::OWNER, env.topic, generation.id)
            .await
            .unwrap(),
        Some(generation)
    );

    let mut comp = Job::queued_for_lesson(
        JobId::new(uid(0x701)),
        env.topic,
        one.id,
        JobKind::LessonCompletion,
        T0,
    );
    env.jobs.insert(&comp).await.unwrap();
    comp.start(T0).unwrap();
    env.jobs.update(&comp, JobStatus::Queued).await.unwrap();
    comp.succeed(
        JobResult::LessonCompletion {
            lesson_id: one.id,
            record_count: 2,
            term_count: 3,
            review_card_count: 4,
        },
        T0,
    )
    .unwrap();
    env.jobs.update(&comp, JobStatus::Running).await.unwrap();
    assert_eq!(
        env.jobs
            .get(domain::UserId::OWNER, env.topic, comp.id)
            .await
            .unwrap(),
        Some(comp)
    );
}

#[tokio::test]
async fn the_latest_job_is_found_however_many_jobs_the_topic_has() {
    let env = env().await;
    let one = lesson(&env, 1).await;
    let fail = |mut j: Job| {
        j.start(T0).unwrap();
        j.fail(
            domain::JobErrorCode::Timeout,
            domain::ContentLanguage::It,
            T0,
        )
        .unwrap();
        j
    };
    let completion = Job::queued_for_lesson(
        JobId::new(uid(0x800)),
        env.topic,
        one.id,
        JobKind::LessonCompletion,
        T0,
    );
    env.jobs.insert(&completion).await.unwrap();
    env.jobs
        .update(&fail(completion.clone()), JobStatus::Queued)
        .await
        .unwrap();
    let mut newest = None;
    for n in 1..=120_u32 {
        let job = Job::queued(
            JobId::new(uid(0x900 + u128::from(n))),
            env.topic,
            JobKind::Research,
            T0 + time::Duration::seconds(i64::from(n)),
        );
        env.jobs.insert(&job).await.unwrap();
        let failed = fail(job);
        env.jobs.update(&failed, JobStatus::Queued).await.unwrap();
        newest = Some(failed);
    }
    let found = env
        .jobs
        .latest(env.topic, JobKind::LessonCompletion, Some(one.id))
        .await
        .unwrap();
    assert_eq!(found.map(|j| j.id), Some(completion.id));
    let found = env
        .jobs
        .latest(env.topic, JobKind::Research, None)
        .await
        .unwrap();
    assert_eq!(found.map(|j| j.id), newest.map(|j| j.id));
    // A topic-level query never returns a lesson's job, nor the reverse.
    assert!(
        env.jobs
            .latest(env.topic, JobKind::LessonCompletion, None)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        env.jobs
            .latest(env.topic, JobKind::Research, Some(one.id))
            .await
            .unwrap()
            .is_none()
    );
}

fn key(raw: &str) -> domain::SkillKey {
    domain::SkillKey::parse(raw).unwrap()
}

#[tokio::test]
async fn kind_branch_and_skills_round_trip_and_default_to_a_plain_lesson() {
    let env = env().await;
    let plain = lesson(&env, 1).await;
    assert_eq!(plain.kind, domain::LessonKind::Lesson);
    assert_eq!(
        (plain.branch_key.clone(), plain.skill_keys.len()),
        (None, 0)
    );
    assert_eq!(plain.assessment_result, None);

    let mut new = generated(&env, 2);
    new.kind = domain::LessonKind::BranchAssessment;
    new.branch_key = Some(key("ownership"));
    new.skill_keys = vec![key("moves"), key("borrows")];
    let stored = env.lessons.insert_generated(&new).await.unwrap();
    assert_eq!(stored.kind, domain::LessonKind::BranchAssessment);
    assert_eq!(stored.branch_key, Some(key("ownership")));
    assert_eq!(stored.skill_keys, vec![key("moves"), key("borrows")]);
    let got = env
        .lessons
        .get(domain::UserId::OWNER, stored.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(got.lesson, stored);
}

#[tokio::test]
async fn the_database_refuses_a_kind_and_branch_that_do_not_match() {
    let env = env().await;
    // (kind, branch): a diagnostic and a branch assessment need a branch, the
    // final assessment must not have one.
    for (kind, branch) in [
        (domain::LessonKind::Diagnostic, None),
        (domain::LessonKind::BranchAssessment, None),
        (domain::LessonKind::FinalAssessment, Some(key("ownership"))),
    ] {
        let mut new = generated(&env, 1);
        new.kind = kind;
        new.branch_key = branch;
        assert!(env.lessons.insert_generated(&new).await.is_err(), "{kind}");
    }
    let mut ok = generated(&env, 1);
    ok.kind = domain::LessonKind::FinalAssessment;
    env.lessons.insert_generated(&ok).await.unwrap();
    // A result only belongs to an assessment.
    let plain = lesson(&env, 2).await;
    let refused = sqlx::query("UPDATE lessons SET assessment_result = '{}' WHERE id = ?")
        .bind(plain.id.to_string())
        .execute(&env.pool)
        .await;
    assert!(refused.is_err());
}

#[tokio::test]
async fn assessments_lists_only_assessment_lessons_with_result_and_end_time() {
    let env = env().await;
    let mut diagnostic = generated(&env, 1);
    diagnostic.kind = domain::LessonKind::Diagnostic;
    diagnostic.branch_key = Some(key("ownership"));
    let mut branch = generated(&env, 2);
    branch.kind = domain::LessonKind::BranchAssessment;
    branch.branch_key = Some(key("ownership"));
    let mut fin = generated(&env, 3);
    fin.kind = domain::LessonKind::FinalAssessment;
    for new in [&diagnostic, &branch, &fin] {
        env.lessons.insert_generated(new).await.unwrap();
    }
    lesson(&env, 4).await;
    let ended = "2026-11-10T08:30:00.000Z";
    sqlx::query("UPDATE lessons SET assessment_result = ?, assessment_ended_at = ? WHERE id = ?")
        .bind(r#"{"status":"failed","failed_skill_keys":["moves"],"integrated_passed":false}"#)
        .bind(ended)
        .bind(branch.id.to_string())
        .execute(&env.pool)
        .await
        .unwrap();

    let got = env
        .lessons
        .assessments(domain::UserId::OWNER, env.topic)
        .await
        .unwrap();
    assert_eq!(
        got.iter()
            .map(|a| (a.lesson_id, a.kind))
            .collect::<Vec<_>>(),
        [
            (diagnostic.id, domain::LessonKind::Diagnostic),
            (branch.id, domain::LessonKind::BranchAssessment),
            (fin.id, domain::LessonKind::FinalAssessment),
        ]
    );
    assert_eq!(got[1].branch_key, Some(key("ownership")));
    assert_eq!(got[2].branch_key, None);
    assert_eq!((got[0].result.clone(), got[0].ended_at), (None, None));
    assert_eq!(
        got[1].result,
        Some(domain::AssessmentResult {
            status: domain::AssessmentStatus::Failed,
            failed_skill_keys: vec![key("moves")],
            integrated_passed: Some(false),
        })
    );
    assert_eq!(got[1].ended_at, Some(parse_ts(ended).unwrap()));
    // The lesson itself carries the result too.
    let lesson = env
        .lessons
        .get(domain::UserId::OWNER, branch.id)
        .await
        .unwrap()
        .unwrap()
        .lesson;
    assert_eq!(lesson.assessment_result, got[1].result);
    // Another user sees nothing.
    let other = env
        .lessons
        .assessments(domain::UserId::new(uid(77)), env.topic)
        .await
        .unwrap();
    assert_eq!(other.len(), 0);
}

#[tokio::test]
async fn an_assessment_result_and_its_end_time_are_written_together_once() {
    let env = env().await;
    let mut branch = generated(&env, 1);
    branch.kind = domain::LessonKind::BranchAssessment;
    branch.branch_key = Some(key("ownership"));
    env.lessons.insert_generated(&branch).await.unwrap();
    let plain = lesson(&env, 2).await;
    let first = domain::AssessmentResult {
        status: domain::AssessmentStatus::Failed,
        failed_skill_keys: vec![key("moves")],
        integrated_passed: None,
    };
    let at = parse_ts("2026-11-10T08:30:00.000Z").unwrap();
    assert!(
        env.lessons
            .set_assessment_result(branch.id, &first, at)
            .await
            .unwrap()
    );
    // A retry computes it again: the stored result and the end stay.
    let second = domain::AssessmentResult {
        status: domain::AssessmentStatus::Passed,
        failed_skill_keys: vec![],
        integrated_passed: Some(true),
    };
    assert!(
        !env.lessons
            .set_assessment_result(branch.id, &second, at + time::Duration::hours(1))
            .await
            .unwrap()
    );
    let got = env
        .lessons
        .assessments(domain::UserId::OWNER, env.topic)
        .await
        .unwrap();
    assert_eq!(
        (got[0].result.clone(), got[0].ended_at),
        (Some(first), Some(at))
    );
    // A plain lesson takes no result; a missing lesson is not found.
    assert!(
        !env.lessons
            .set_assessment_result(plain.id, &second, at)
            .await
            .unwrap()
    );
    let gone = domain::LessonId::new(uid(999));
    assert!(matches!(
        env.lessons.set_assessment_result(gone, &second, at).await,
        Err(domain::RepositoryError::NotFound)
    ));
}
