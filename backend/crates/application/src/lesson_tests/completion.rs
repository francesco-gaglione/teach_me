use super::*;

// ----------------------------------------------------------- completion

fn recorder_reply(extra: Value) -> String {
    let mut reply = json!({
        "records": [{
            "kind": "demonstrated",
            "title": "Compensare uno stop con un altro",
            "body": "Hai scelto la compensazione senza rumore.",
            "evidence": "Hai risposto bene alla domanda sulla compensazione.",
            "evidence_blocks": ["q1"],
            "supersedes": [], "skill_key": null
        }],
        "terms": [{
            "key": "stop", "term": "stop", "definition": "Unità di misura della luce.",
            "avoid": [], "evidence_blocks": ["q1"]
        }],
        "cards": [
            {"front": "Da f/8 a f/5.6 la luce?", "back": "Raddoppia.", "record_index": 0, "term_key": null, "unpassed_block": null},
            {"front": "Che cos'è uno stop?", "back": "Un raddoppio o dimezzamento della luce.", "record_index": null, "term_key": "stop", "unpassed_block": null}
        ]
    });
    if let (Some(base), Some(over)) = (reply.as_object_mut(), extra.as_object()) {
        for (k, v) in over {
            base.insert(k.clone(), v.clone());
        }
    }
    reply.to_string()
}

#[tokio::test]
async fn completing_closes_the_lesson_and_refuses_later_attempts() {
    let env = LessonEnv::new(vec![]).await;
    let lesson = env.store_lesson(lesson_doc()).await;
    let job = env
        .lessons()
        .complete(domain::UserId::OWNER, lesson.id)
        .await
        .unwrap();
    assert_eq!(
        (job.kind, job.status),
        (JobKind::LessonCompletion, JobStatus::Queued)
    );
    assert_eq!(env.lesson(lesson.id).status, LessonStatus::Completed);
    assert!(env.lesson(lesson.id).completed_at.is_some());
    assert!(matches!(
        env.lessons()
            .complete(domain::UserId::OWNER, lesson.id)
            .await,
        Err(AppError::Conflict(ConflictReason::LessonCompleted))
    ));
    let body = json!({"attempts": [
        {"block_id": "q1", "attempt_number": 1, "answer": {"option": "c"}, "outcome": "correct", "answered_at": t("08:40")}
    ]});
    assert!(matches!(
        env.attempts()
            .record(domain::UserId::OWNER, lesson.id, &body)
            .await,
        Err(AppError::Conflict(ConflictReason::LessonCompleted))
    ));
}

#[tokio::test]
async fn two_lessons_can_be_completing_at_the_same_time() {
    let env = LessonEnv::new(vec![]).await;
    let one = env.store_lesson(lesson_doc()).await;
    let two = env.store_lesson(lesson_doc()).await;
    env.lessons()
        .complete(domain::UserId::OWNER, one.id)
        .await
        .unwrap();
    env.lessons()
        .complete(domain::UserId::OWNER, two.id)
        .await
        .unwrap();
}

#[tokio::test]
async fn the_recorder_output_is_stored_atomically_with_cards_and_terms() {
    let env = LessonEnv::new(vec![
        say(&grade_json("correct", Value::Null)),
        say(&recorder_reply(json!({}))),
    ])
    .await;
    let lesson = env.store_lesson(lesson_doc()).await;
    answer_q1_right(&env, &lesson).await;
    // An open answer left pending (the grader had failed): the job grades it.
    env.f.repo.0.lock().unwrap().attempts.push(Attempt {
        id: domain::AttemptId::new(Uuid::from_u128(0x4444)),
        lesson_id: lesson.id,
        block_id: "oa1".into(),
        kind: domain::ExerciseKind::OpenAnswer,
        attempt_number: 1,
        answer: domain::Answer::Text("Accorcio il tempo e apro il diaframma".into()),
        outcome: Outcome::Pending,
        grade: None,
        answered_at: datetime!(2026-11-09 15:10 UTC),
        created_at: datetime!(2026-11-09 15:10 UTC),
    });
    let job = completed(&env, &lesson).await;

    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_eq!(
        job.result,
        Some(JobResult::LessonCompletion {
            lesson_id: lesson.id,
            record_count: 1,
            term_count: 1,
            review_card_count: 2
        })
    );
    assert_eq!(env.steps(), ["grading", "assessing", "recording", "saving"]);
    let s = env.f.repo.0.lock().unwrap();
    assert_eq!(
        s.attempts
            .iter()
            .find(|a| a.block_id == "oa1")
            .unwrap()
            .outcome,
        Outcome::Correct
    );
    assert_eq!((s.records.len(), s.terms.len(), s.cards.len()), (1, 1, 2));
    assert_eq!(s.records[0].number, 1);
    assert_eq!(s.records[0].lesson_id, lesson.id);
    assert!(matches!(s.cards[0].origin, CardOrigin::Record(_)));
    assert!(matches!(s.cards[1].origin, CardOrigin::Term(_)));
    drop(s);
    let calls = env.f.llm.requests.lock().unwrap();
    assert_eq!(calls[1].role, domain::llm::LlmRole::Recorder);
    let ctx = &calls[1].system[1].text;
    assert!(ctx.contains("[q1] quiz_single"), "{ctx}");
    assert!(ctx.contains("Tentativo 1:"), "{ctx}");
    assert!(
        ctx.contains("Nessun tentativo."),
        "exercises without attempts are listed too"
    );
}

#[tokio::test]
async fn without_a_passed_exercise_nothing_is_recorded_and_the_recorder_is_not_called() {
    let env = LessonEnv::new(vec![]).await;
    let lesson = env.store_lesson(lesson_doc()).await;
    let body = json!({"attempts": [
        {"block_id": "q1", "attempt_number": 1, "answer": {"option": "a"}, "outcome": "incorrect", "answered_at": t("08:40")}
    ]});
    env.attempts()
        .record(domain::UserId::OWNER, lesson.id, &body)
        .await
        .unwrap();
    let job = completed(&env, &lesson).await;
    assert_eq!(job.status, JobStatus::Succeeded);
    assert_eq!(
        job.result,
        Some(JobResult::LessonCompletion {
            lesson_id: lesson.id,
            record_count: 0,
            term_count: 0,
            review_card_count: 0
        })
    );
    assert_eq!(env.calls(), 0);
    assert!(env.f.repo.0.lock().unwrap().records.is_empty());
}

#[tokio::test]
async fn a_pending_answer_that_cannot_be_graded_does_not_count_as_passed() {
    // The request's grading fails, then the job's two tries fail too: no
    // passed attempt remains, so the Recorder is never asked.
    let body = json!({"attempts": [
        {"block_id": "oa1", "attempt_number": 1, "answer": {"text": "risposta"}, "answered_at": t("08:40")}
    ]});
    let env = LessonEnv::new(vec![say("no"), say("no"), say("no")]).await;
    let lesson = env.store_lesson(lesson_doc()).await;
    env.attempts()
        .record(domain::UserId::OWNER, lesson.id, &body)
        .await
        .unwrap();
    let job = completed(&env, &lesson).await;
    assert_eq!(job.status, JobStatus::Succeeded);
    assert_eq!(env.attempts_of(lesson.id)[0].outcome, Outcome::Pending);
    assert_eq!(
        env.calls(),
        3,
        "one in the request, two in the job, no Recorder"
    );
}

#[tokio::test]
async fn a_misconception_needs_a_first_failure_and_a_later_pass() {
    // q1 passed at the first try: calling it a corrected misconception is invalid.
    let wrong = recorder_reply(json!({"records": [{
        "kind": "misconception_corrected", "title": "t", "body": "b", "evidence": "e",
        "evidence_blocks": ["q1"], "supersedes": [], "skill_key": null
    }], "cards": []}));
    let env = LessonEnv::new(vec![
        say(&wrong),
        say(&recorder_reply(json!({"cards": []}))),
    ])
    .await;
    let lesson = env.store_lesson(lesson_doc()).await;
    answer_q1_right(&env, &lesson).await;
    let job = completed(&env, &lesson).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    {
        let calls = env.f.llm.requests.lock().unwrap();
        assert_eq!(calls[1].trace_label, "recorder.repair");
        assert_eq!(calls[1].system, calls[0].system);
        let text = format!("{:?}", calls[1].messages);
        assert!(text.contains("misconception_corrected"), "{text}");
    }
    assert_eq!(
        env.f.repo.0.lock().unwrap().records[0].kind,
        RecordKind::Demonstrated
    );

    // Still wrong after the repair: invalid_output, nothing stored.
    let env = LessonEnv::new(vec![say(&wrong), say(&wrong)]).await;
    let lesson = env.store_lesson(lesson_doc()).await;
    answer_q1_right(&env, &lesson).await;
    let job = completed(&env, &lesson).await;
    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(job.error.unwrap().code, JobErrorCode::InvalidOutput);
    let s = env.f.repo.0.lock().unwrap();
    assert_eq!(
        (
            s.records.len(),
            s.terms.len(),
            s.cards.len(),
            s.completions.len()
        ),
        (0, 0, 0, 0)
    );
}

#[tokio::test]
async fn a_misconception_corrected_by_a_second_attempt_is_recorded() {
    let reply = recorder_reply(json!({"records": [{
        "kind": "misconception_corrected", "title": "Più opzioni corrette", "body": "Hai visto che serve ogni opzione corretta.",
        "evidence": "Hai sbagliato e poi corretto.", "evidence_blocks": ["qm"], "supersedes": [], "skill_key": null
    }], "terms": [], "cards": []}));
    let env = LessonEnv::new(vec![say(&reply)]).await;
    let lesson = env.store_lesson(doc_with_retryable_exercises()).await;
    for (n, answer, outcome) in [(1, "b", "incorrect"), (2, "a", "correct")] {
        let body = json!({"attempts": [
            {"block_id": "qm", "attempt_number": n, "answer": {"options": [answer]}, "outcome": outcome, "answered_at": t("08:40")}
        ]});
        env.attempts()
            .record(domain::UserId::OWNER, lesson.id, &body)
            .await
            .unwrap();
    }
    let job = completed(&env, &lesson).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_eq!(
        env.f.repo.0.lock().unwrap().records[0].kind,
        RecordKind::MisconceptionCorrected
    );
}

#[tokio::test]
async fn a_superseding_record_suspends_the_cards_of_the_one_it_replaces() {
    let reply = recorder_reply(json!({
        "records": [{
            "kind": "demonstrated", "title": "Compensazione completa", "body": "Ora compensi con ogni leva.",
            "evidence": "Hai risposto bene.", "evidence_blocks": ["q1"], "supersedes": [1], "skill_key": null
        }],
        "terms": [{"key": "stop", "term": "Stop", "definition": "Raddoppio o dimezzamento della luce.", "avoid": ["step"], "evidence_blocks": ["q1"]}],
        "cards": [{"front": "Compensare?", "back": "Con un'altra leva.", "record_index": 0, "term_key": null, "unpassed_block": null}]
    }));
    let env = LessonEnv::new(vec![say(&reply)]).await;
    let earlier = env.store_lesson(lesson_doc()).await;
    let lesson = env.store_lesson(lesson_doc()).await;
    let topic = env.f.topic;
    {
        let mut s = env.f.repo.0.lock().unwrap();
        let old = LearningRecordId::new(Uuid::from_u128(0x91));
        s.records.push(LearningRecord {
            skill_key: None,
            id: old,
            topic_id: topic,
            number: 1,
            kind: RecordKind::Demonstrated,
            title: "Primo".into(),
            body: "b".into(),
            evidence: "e".into(),
            status: RecordStatus::Active,
            superseded_by: None,
            lesson_id: earlier.id,
            created_at: datetime!(2026-11-08 10:00 UTC),
        });
        let term = GlossaryTermId::new(Uuid::from_u128(0x92));
        s.terms.push(GlossaryTerm {
            skill_key: None,
            id: term,
            topic_id: topic,
            key: "stop".into(),
            term: "stop".into(),
            definition: "Vecchia.".into(),
            avoid: vec![],
            lesson_id: earlier.id,
            first_lesson_id: Some(earlier.id),
            created_at: datetime!(2026-11-08 10:00 UTC),
            updated_at: datetime!(2026-11-08 10:00 UTC),
        });
        for (n, origin) in [
            (0x93, CardOrigin::Record(old)),
            (0x94, CardOrigin::Term(term)),
        ] {
            s.cards.push(ReviewCard {
                skill_key: None,
                id: ReviewCardId::new(Uuid::from_u128(n)),
                topic_id: topic,
                lesson_id: earlier.id,
                origin,
                front: "f".into(),
                back: "b".into(),
                status: CardStatus::Active,
                suspension: None,
                schedule: domain::CardSchedule::initial(datetime!(2026-11-08 10:00 UTC)),
                created_at: datetime!(2026-11-08 10:00 UTC),
                to_consolidate: false,
            });
        }
    }
    answer_q1_right(&env, &lesson).await;
    let job = completed(&env, &lesson).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);

    let s = env.f.repo.0.lock().unwrap();
    let old = s.records.iter().find(|r| r.number == 1).unwrap();
    let new = s.records.iter().find(|r| r.number == 2).unwrap();
    assert_eq!(
        (old.status, old.superseded_by),
        (RecordStatus::Superseded, Some(new.id))
    );
    assert_eq!(new.status, RecordStatus::Active);
    let by_front = |f: &str| s.cards.iter().find(|c| c.front == f).unwrap();
    assert_eq!(
        by_front("f").status,
        CardStatus::Suspended,
        "the replaced record's card"
    );
    assert_eq!(
        s.cards
            .iter()
            .filter(|c| c.status == CardStatus::Suspended)
            .count(),
        1,
        "the term's card stays"
    );
    assert_eq!(by_front("Compensare?").status, CardStatus::Active);
    // The term was revised in place, not duplicated.
    assert_eq!(s.terms.len(), 1);
    assert_eq!(
        (s.terms[0].term.as_str(), s.terms[0].lesson_id),
        ("Stop", lesson.id)
    );
    assert_eq!(s.terms[0].avoid, ["step"]);
    assert_eq!(s.terms[0].created_at, datetime!(2026-11-08 10:00 UTC));
}

#[tokio::test]
async fn superseding_a_record_that_is_not_active_is_rejected() {
    let reply = recorder_reply(json!({"records": [{
        "kind": "demonstrated", "title": "t", "body": "b", "evidence": "e",
        "evidence_blocks": ["q1"], "supersedes": [7], "skill_key": null
    }], "terms": [], "cards": []}));
    let env = LessonEnv::new(vec![say(&reply), say(&reply)]).await;
    let lesson = env.store_lesson(lesson_doc()).await;
    answer_q1_right(&env, &lesson).await;
    let job = completed(&env, &lesson).await;
    assert_eq!(job.error.unwrap().code, JobErrorCode::InvalidOutput);
}

#[tokio::test]
async fn two_records_replacing_the_same_one_are_repaired_not_an_internal_error() {
    let two = |()| {
        json!({"records": [
            {"kind": "demonstrated", "title": "a", "body": "b", "evidence": "e", "evidence_blocks": ["q1"], "supersedes": [1], "skill_key": null},
            {"kind": "demonstrated", "title": "c", "body": "d", "evidence": "e", "evidence_blocks": ["q1"], "supersedes": [1], "skill_key": null}
        ], "terms": [], "cards": []})
        .to_string()
    };
    let env = LessonEnv::new(vec![say(&two(())), say(&two(()))]).await;
    let earlier = env.store_lesson(lesson_doc()).await;
    let lesson = env.store_lesson(lesson_doc()).await;
    env.f.repo.0.lock().unwrap().records.push(LearningRecord {
        skill_key: None,
        id: LearningRecordId::new(Uuid::from_u128(0x91)),
        topic_id: env.f.topic,
        number: 1,
        kind: RecordKind::Demonstrated,
        title: "Primo".into(),
        body: "b".into(),
        evidence: "e".into(),
        status: RecordStatus::Active,
        superseded_by: None,
        lesson_id: earlier.id,
        created_at: datetime!(2026-11-08 10:00 UTC),
    });
    answer_q1_right(&env, &lesson).await;
    let job = completed(&env, &lesson).await;
    assert_eq!(job.error.unwrap().code, JobErrorCode::InvalidOutput);
    assert_eq!(env.calls(), 2, "one repair was asked");
    let calls = env.f.llm.requests.lock().unwrap();
    assert!(format!("{:?}", calls[1].messages).contains("già sostituito"));
}

#[tokio::test]
async fn a_storage_failure_while_recording_stores_nothing_and_fails_the_job() {
    let env = LessonEnv::new(vec![say(&recorder_reply(json!({})))]).await;
    let lesson = env.store_lesson(lesson_doc()).await;
    answer_q1_right(&env, &lesson).await;
    env.f.repo.0.lock().unwrap().fail_learning_writes = true;
    let job = completed(&env, &lesson).await;
    assert_eq!(job.error.unwrap().code, JobErrorCode::Internal);
    let s = env.f.repo.0.lock().unwrap();
    assert!(s.records.is_empty() && s.terms.is_empty() && s.cards.is_empty());
}

#[tokio::test]
async fn the_view_hides_rubrics_and_lists_what_the_completion_produced() {
    let env = LessonEnv::new(vec![say(&recorder_reply(json!({})))]).await;
    let lesson = env.store_lesson(lesson_doc()).await;
    answer_q1_right(&env, &lesson).await;
    let before = env
        .lessons()
        .view(domain::UserId::OWNER, lesson.id)
        .await
        .unwrap();
    assert!(before.completion.is_none());
    assert!(!before.document.to_string().contains("rubric"));
    assert_eq!(before.attempts.len(), 1);
    assert_eq!(before.lesson.status, LessonStatus::InProgress);

    completed(&env, &lesson).await;
    let after = env
        .lessons()
        .view(domain::UserId::OWNER, lesson.id)
        .await
        .unwrap();
    let completion = after.completion.unwrap();
    assert_eq!(completion.job.unwrap().status, JobStatus::Succeeded);
    assert_eq!(
        (
            completion.outputs.records.len(),
            completion.outputs.terms.len(),
            completion.outputs.review_card_count
        ),
        (1, 1, 2)
    );
}

#[tokio::test]
async fn a_failed_completion_job_can_be_retried_per_lesson() {
    let env = LessonEnv::new(vec![say("non json"), say("ancora no")]).await;
    let one = env.store_lesson(lesson_doc()).await;
    let two = env.store_lesson(lesson_doc()).await;
    answer_q1_right(&env, &one).await;
    let failed = completed(&env, &one).await;
    assert_eq!(failed.status, JobStatus::Failed);
    // Another lesson's completion does not make this failure "not the newest".
    env.lessons()
        .complete(domain::UserId::OWNER, two.id)
        .await
        .unwrap();
    let retried = env
        .f
        .jobs
        .retry(domain::UserId::OWNER, env.f.topic, failed.id)
        .await
        .unwrap();
    assert_eq!(
        (retried.status, retried.attempt, retried.lesson_id),
        (JobStatus::Queued, 0, Some(one.id))
    );
}

#[tokio::test]
async fn lessons_list_newest_first_and_the_glossary_is_alphabetical() {
    let env = LessonEnv::new(vec![]).await;
    for _ in 0..3 {
        env.store_lesson(lesson_doc()).await;
    }
    let page = env
        .lessons()
        .list(
            domain::UserId::OWNER,
            env.f.topic,
            domain::PageRequest {
                after: None,
                limit: 2,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        page.items
            .iter()
            .map(|l| l.lesson.number)
            .collect::<Vec<_>>(),
        [3, 2]
    );
    let next = env
        .lessons()
        .list(
            domain::UserId::OWNER,
            env.f.topic,
            domain::PageRequest {
                after: page.next,
                limit: 2,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        next.items
            .iter()
            .map(|l| l.lesson.number)
            .collect::<Vec<_>>(),
        [1]
    );
    assert!(next.next.is_none());

    let lesson_id = LessonId::new(Uuid::from_u128(0x700));
    {
        let mut s = env.f.repo.0.lock().unwrap();
        for (i, (key, term)) in [("b", "beta"), ("a", "Zeta"), ("c", "alfa")]
            .into_iter()
            .enumerate()
        {
            s.terms.push(GlossaryTerm {
                skill_key: None,
                id: GlossaryTermId::new(Uuid::from_u128(i as u128 + 1)),
                topic_id: env.f.topic,
                key: key.into(),
                term: term.into(),
                definition: "d".into(),
                avoid: vec![],
                lesson_id,
                first_lesson_id: Some(lesson_id),
                created_at: datetime!(2026-11-08 10:00 UTC),
                updated_at: datetime!(2026-11-08 10:00 UTC),
            });
        }
    }
    let terms = env
        .lessons()
        .glossary(
            domain::UserId::OWNER,
            env.f.topic,
            domain::PageRequest {
                after: None,
                limit: 10,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        terms
            .items
            .iter()
            .map(|t| t.term.as_str())
            .collect::<Vec<_>>(),
        ["alfa", "beta", "Zeta"]
    );
}

#[tokio::test]
async fn a_saved_lesson_with_long_inline_code_is_still_served() {
    // Lessons stored before contract v1.4 may break `inline_code_too_long`:
    // reading never re-validates.
    let env = LessonEnv::new(vec![]).await;
    let mut doc = lesson_doc();
    doc["blocks"][1]["text"] = json!("Vedi `let a = 1; let b = a; let c = b; println!(\"{c}\");`.");
    let lesson = env.store_lesson(doc).await;
    let view = env
        .lessons()
        .view(domain::UserId::OWNER, lesson.id)
        .await
        .unwrap();
    assert!(view.document.to_string().contains("let c = b;"));
}

#[tokio::test]
async fn the_recorder_is_shown_the_skills_and_the_one_each_exercise_evidences_only_when_given() {
    let mut doc = lesson_doc();
    let blocks = doc["blocks"].as_array_mut().unwrap();
    let q1 = blocks.iter_mut().find(|b| b["id"] == "q1").unwrap();
    q1["skill"] = json!("stop");

    // Production wiring: no skills source, so no section; the exercise's key
    // is part of the exercise itself and shows.
    let env = LessonEnv::new(vec![
        say(&grade_json("correct", Value::Null)),
        say(&recorder_reply(json!({}))),
    ])
    .await
    .with_skills(&generation::skill_tree())
    .await;
    let lesson = env.store_lesson(doc.clone()).await;
    answer_q1_right(&env, &lesson).await;
    let job = completed(&env, &lesson).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    {
        let calls = env.f.llm.requests.lock().unwrap();
        let ctx = &calls[calls.len() - 1].system[1].text;
        assert!(!ctx.contains("Skill attive"), "{ctx}");
        assert!(ctx.contains("[q1] quiz_single"), "{ctx}");
        assert!(ctx.contains("\nSkill: stop"), "{ctx}");
    }

    let mut env = LessonEnv::new(vec![
        say(&grade_json("correct", Value::Null)),
        say(&reply_with_key(json!("stop")).to_string()),
    ])
    .await
    .with_skills(&generation::skill_tree())
    .await;
    env.recorder_skills = true;
    let lesson = env.store_lesson(doc).await;
    answer_q1_right(&env, &lesson).await;
    let job = completed(&env, &lesson).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let calls = env.f.llm.requests.lock().unwrap();
    let ctx = &calls[calls.len() - 1].system[1].text;
    assert!(
        ctx.contains("\n\n## Skill attive dell'argomento\n- [stop] Abilità stop (branch: main)\n"),
        "{ctx}"
    );
}

/// A diagnostic whose only open answer was sent and stayed pending.
async fn pending_diagnostic(env: &LessonEnv, kind: domain::LessonKind, purpose: &str) -> Lesson {
    let lesson = env
        .store_generated(
            domain::TopicMode::Socratic,
            kind,
            Some(domain::SkillKey::parse("rust").unwrap()),
            with_purpose(lesson_doc(), purpose),
            plan_json(),
        )
        .await;
    env.attempts()
        .record(
            domain::UserId::OWNER,
            lesson.id,
            &open_attempt(1, "risposta"),
        )
        .await
        .unwrap();
    lesson
}

#[tokio::test]
async fn the_job_grades_a_pending_diagnostic_as_a_standard_attempt() {
    // "incorrect": nothing is passed, so the Recorder is not asked.
    let env = LessonEnv::new(vec![say(&socratic_grade(
        "incorrect",
        Some((1, "E se?")),
        true,
    ))])
    .await;
    let lesson = pending_diagnostic(&env, domain::LessonKind::Diagnostic, "diagnostic").await;
    assert_eq!(env.calls(), 0, "deferred in the request");
    let job = completed(&env, &lesson).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let a = &env.attempts_of(lesson.id)[0];
    assert_eq!(a.outcome, Outcome::Incorrect);
    let g = a.grade.as_ref().unwrap();
    assert!(
        g.follow_up.is_none() && !g.explained,
        "no follow-up, not explained"
    );
    assert_eq!(env.calls(), 1);
}

#[tokio::test]
async fn an_assessment_job_fails_on_a_pending_answer_and_the_retry_grades_it_once() {
    for kind in [
        domain::LessonKind::Diagnostic,
        domain::LessonKind::BranchAssessment,
        domain::LessonKind::FinalAssessment,
    ] {
        let purpose = if kind == domain::LessonKind::Diagnostic {
            "diagnostic"
        } else {
            "assessment"
        };
        // The request's call (assessments only) and the job's two tries fail;
        // after the retry the Grader answers.
        let mut replies = vec![];
        if kind != domain::LessonKind::Diagnostic {
            replies.push(say("no"));
        }
        replies.extend([
            say("no"),
            say("no"),
            say(&grade_json("incorrect", Value::Null)),
        ]);
        let env = LessonEnv::new(replies).await;
        let lesson = pending_diagnostic(&env, kind, purpose).await;
        let failed = completed(&env, &lesson).await;
        assert_eq!(failed.status, JobStatus::Failed, "{kind:?}");
        assert_eq!(failed.error.unwrap().code, JobErrorCode::UpstreamFailed);
        assert_eq!(env.attempts_of(lesson.id)[0].outcome, Outcome::Pending);

        env.f
            .jobs
            .retry(domain::UserId::OWNER, env.f.topic, failed.id)
            .await
            .unwrap();
        assert!(env.runner().run_next().await.unwrap());
        assert_eq!(env.job(failed.id).status, JobStatus::Succeeded, "{kind:?}");
        let calls = env.calls();
        assert_eq!(env.attempts_of(lesson.id)[0].outcome, Outcome::Incorrect);

        // A second run of the job has nothing to grade: no further call.
        assert_eq!(env.calls(), calls);
    }
}

#[tokio::test]
async fn a_pending_answer_in_a_plain_lesson_does_not_fail_the_job() {
    // Already covered by the test of the pending answer that cannot be graded;
    // this one pins the purpose `integrated` as well.
    let env = LessonEnv::new(vec![say("no"), say("no"), say("no")]).await;
    let lesson = env
        .store_socratic_lesson(with_purpose(lesson_doc(), "integrated"))
        .await;
    env.attempts()
        .record(
            domain::UserId::OWNER,
            lesson.id,
            &open_attempt(1, "risposta"),
        )
        .await
        .unwrap();
    let job = completed(&env, &lesson).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_eq!(env.attempts_of(lesson.id)[0].outcome, Outcome::Pending);
}

/// A stored lesson of `kind` whose `oa1` has `purpose`, answered once.
async fn answered(env: &LessonEnv, kind: domain::LessonKind, purpose: &str) -> Lesson {
    let lesson = env
        .store_generated(
            domain::TopicMode::Socratic,
            kind,
            Some(domain::SkillKey::parse("rust").unwrap()),
            with_purpose(lesson_doc(), purpose),
            plan_json(),
        )
        .await;
    env.attempts()
        .record(
            domain::UserId::OWNER,
            lesson.id,
            &open_attempt(1, "risposta"),
        )
        .await
        .unwrap();
    lesson
}

#[tokio::test]
async fn the_job_grades_a_pending_assessment_or_surprise_answer_in_strict_mode() {
    for (kind, purpose) in [
        (domain::LessonKind::BranchAssessment, "assessment"),
        (domain::LessonKind::Lesson, "surprise_check"),
    ] {
        // The request's call fails, so the answer is pending; the job's works.
        let env = LessonEnv::new(vec![say("no"), say(&grade_json("incorrect", Value::Null))]).await;
        let lesson = answered(&env, kind, purpose).await;
        let job = completed(&env, &lesson).await;
        assert_eq!(
            job.status,
            JobStatus::Succeeded,
            "{purpose}: {:?}",
            job.error
        );
        assert_eq!(env.attempts_of(lesson.id)[0].outcome, Outcome::Incorrect);
        let calls = env.f.llm.requests.lock().unwrap();
        assert_eq!(calls.len(), 2, "{purpose}");
        assert!(calls[1].system[1].text.contains("strict"), "{purpose}");
    }
}

#[tokio::test]
async fn the_job_grades_a_pending_integrated_answer_with_its_rubric_points() {
    let partial =
        json!({"verdict": "partial", "feedback": "Rivedi il secondo passo.", "misconception": null,
        "follow_up": null, "explained": false, "points_met": [0]})
        .to_string();
    let env = LessonEnv::new(vec![say("no"), say(&partial)]).await;
    let lesson = answered(&env, domain::LessonKind::FinalAssessment, "integrated").await;
    let job = completed(&env, &lesson).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_eq!(env.attempts_of(lesson.id)[0].outcome, Outcome::Partial);
    let calls = env.f.llm.requests.lock().unwrap();
    let context = &calls[1].system[1].text;
    assert!(
        context.contains("0. Primo passo.") && context.contains("1. Secondo passo."),
        "{context}"
    );
}

#[tokio::test]
async fn a_final_assessment_fails_when_its_integrated_answer_stays_pending() {
    let env = LessonEnv::new(vec![say("no"), say("no"), say("no")]).await;
    let lesson = answered(&env, domain::LessonKind::FinalAssessment, "integrated").await;
    let job = completed(&env, &lesson).await;
    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(job.error.unwrap().code, JobErrorCode::UpstreamFailed);
    assert_eq!(env.attempts_of(lesson.id)[0].outcome, Outcome::Pending);
}

/// A lesson whose q1 evidences `q1_skill` (if any), completed with the given
/// Recorder replies; `skills` shows the Recorder the Topic's skills.
async fn recorded_with_skill(
    q1_skill: Option<&str>,
    skills: bool,
    replies: &[Value],
) -> (LessonEnv, domain::Job) {
    let mut doc = lesson_doc();
    if let Some(skill) = q1_skill {
        let blocks = doc["blocks"].as_array_mut().unwrap();
        blocks.iter_mut().find(|b| b["id"] == "q1").unwrap()["skill"] = json!(skill);
    }
    let mut script = Vec::new();
    script.extend(replies.iter().map(|r| say(&r.to_string())));
    let mut env = LessonEnv::new(script)
        .await
        .with_skills(&generation::skill_tree())
        .await;
    env.recorder_skills = skills;
    let lesson = env.store_lesson(doc).await;
    answer_q1_right(&env, &lesson).await;
    let job = completed(&env, &lesson).await;
    (env, job)
}

fn reply_with_key(key: Value) -> Value {
    let mut reply: Value = serde_json::from_str(&recorder_reply(json!({}))).unwrap();
    reply["records"][0]["skill_key"] = key;
    reply
}

fn saved_skill(env: &LessonEnv) -> (Option<String>, Vec<Option<String>>) {
    let state = env.f.repo.0.lock().unwrap();
    (
        state.records[0].skill_key.as_ref().map(ToString::to_string),
        state
            .cards
            .iter()
            .map(|c| c.skill_key.as_ref().map(ToString::to_string))
            .collect(),
    )
}

/// The recorder was asked once more, with a message that mentions `needle`.
fn assert_repaired(env: &LessonEnv, needle: &str) {
    let calls = env.f.llm.requests.lock().unwrap();
    assert_eq!(calls[1].trace_label, "recorder.repair");
    let text = format!("{:?}", calls[1].messages);
    assert!(text.contains(needle), "{needle}: {text}");
}

#[tokio::test]
async fn a_valid_skill_key_is_saved_on_the_record_and_its_card_but_not_the_term_card() {
    let (env, job) =
        recorded_with_skill(Some("stop"), true, &[reply_with_key(json!("stop"))]).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_eq!(env.calls(), 1, "no repair");
    let (record, cards) = saved_skill(&env);
    assert_eq!(record.as_deref(), Some("stop"));
    assert_eq!(cards, [Some("stop".to_owned()), None]);
}

#[tokio::test]
async fn a_badly_formatted_skill_key_is_repaired() {
    let (env, job) = recorded_with_skill(
        Some("stop"),
        true,
        &[
            reply_with_key(json!("Stop!")),
            reply_with_key(json!("stop")),
        ],
    )
    .await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_repaired(&env, "non è una chiave valida");
    assert_eq!(saved_skill(&env).0.as_deref(), Some("stop"));
}

#[tokio::test]
async fn an_unknown_skill_key_is_repaired() {
    let (env, job) = recorded_with_skill(
        None,
        true,
        &[
            reply_with_key(json!("nope")),
            reply_with_key(json!("tempo")),
        ],
    )
    .await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_repaired(&env, "non è la chiave di una skill attiva");
    assert_eq!(saved_skill(&env).0.as_deref(), Some("tempo"));
}

#[tokio::test]
async fn a_key_that_differs_from_the_cited_exercise_skill_is_repaired() {
    let (env, job) = recorded_with_skill(
        Some("stop"),
        true,
        &[
            reply_with_key(json!("tempo")),
            reply_with_key(json!("stop")),
        ],
    )
    .await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_repaired(&env, "non coincide con la skill dell'esercizio");
    assert_eq!(saved_skill(&env).0.as_deref(), Some("stop"));
}

#[tokio::test]
async fn a_null_key_is_repaired_when_the_cited_exercise_has_a_skill() {
    let (env, job) = recorded_with_skill(
        Some("stop"),
        true,
        &[reply_with_key(Value::Null), reply_with_key(json!("stop"))],
    )
    .await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_repaired(&env, "è null");
}

#[tokio::test]
async fn a_null_key_is_allowed_when_the_exercise_has_no_skill() {
    let (env, job) = recorded_with_skill(None, true, &[reply_with_key(Value::Null)]).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_eq!(env.calls(), 1, "no repair");
    assert_eq!(saved_skill(&env), (None, vec![None, None]));
}

#[tokio::test]
async fn without_the_skills_the_recorder_may_only_answer_null() {
    let (env, job) = recorded_with_skill(None, false, &[reply_with_key(Value::Null)]).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_eq!(saved_skill(&env).0, None);

    let (env, job) = recorded_with_skill(
        None,
        false,
        &[reply_with_key(json!("stop")), reply_with_key(Value::Null)],
    )
    .await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_repaired(&env, "non è la chiave di una skill attiva");
}
