use super::*;

// ------------------------------------------------------------- attempts

#[tokio::test]
async fn closed_attempts_are_recorded_and_the_first_one_wins() {
    let env = LessonEnv::new(vec![]).await;
    let lesson = env.store_lesson(doc_with_retryable_exercises()).await;
    let svc = env.attempts();
    let first = json!({"attempts": [
        {"block_id": "q1", "attempt_number": 1, "answer": {"option": "c"}, "outcome": "correct", "answered_at": t("08:40")},
        {"block_id": "fc1", "attempt_number": 1, "answer": {"rating": "hard"}, "answered_at": t("08:50")},
        {"block_id": "qm", "attempt_number": 1, "answer": {"options": ["b"]}, "outcome": "incorrect", "answered_at": t("09:00")},
    ]});
    let stored = svc
        .record(domain::UserId::OWNER, lesson.id, &first)
        .await
        .unwrap();
    assert_eq!(stored.len(), 3);
    assert_eq!(stored[0].outcome, Outcome::Correct);
    assert_eq!(
        stored[1].outcome,
        Outcome::Partial,
        "flashcard `hard` is partial"
    );
    assert_eq!(env.lesson(lesson.id).status, LessonStatus::InProgress);

    // The app resends its queue, with a different outcome: the stored one wins.
    let again = json!({"attempts": [
        {"block_id": "q1", "attempt_number": 1, "answer": {"option": "a"}, "outcome": "incorrect", "answered_at": t("10:00")},
        {"block_id": "qm", "attempt_number": 2, "answer": {"options": ["a"]}, "outcome": "correct", "answered_at": t("10:01")},
    ]});
    let stored = svc
        .record(domain::UserId::OWNER, lesson.id, &again)
        .await
        .unwrap();
    assert_eq!(stored[0].id, env.attempts_of(lesson.id)[0].id);
    assert_eq!(
        (stored[0].outcome, stored[0].answer.to_json()),
        (Outcome::Correct, json!({"option": "c"}))
    );
    assert_eq!(stored[1].attempt_number, 2);
    assert_eq!(env.attempts_of(lesson.id).len(), 4, "no duplicates");
}

#[tokio::test]
async fn invalid_batches_are_rejected_whole_with_the_exact_fields() {
    let env = LessonEnv::new(vec![]).await;
    let lesson = env.store_lesson(doc_with_retryable_exercises()).await;
    let svc = env.attempts();
    let bad = json!({"attempts": [
        {"block_id": "q1", "attempt_number": 1, "answer": {"option": "c"}, "outcome": "correct", "answered_at": t("08:40")},
        {"block_id": "nope", "attempt_number": 1, "answer": {"option": "c"}, "outcome": "correct", "answered_at": t("08:40")},
        {"block_id": "q1", "attempt_number": 2, "answer": {"option": "z"}, "answered_at": t("08:40")},
        {"block_id": "fc1", "attempt_number": 1, "answer": {"rating": "good"}, "outcome": "correct", "answered_at": t("08:40")},
        {"block_id": "qm", "attempt_number": 2, "answer": {"options": ["a"]}, "outcome": "correct", "answered_at": t("08:40")},
        {"block_id": "oa1", "attempt_number": 1, "answer": {"text": ""}, "answered_at": "ieri"},
    ]});
    let Err(AppError::InvalidFields(issues)) =
        svc.record(domain::UserId::OWNER, lesson.id, &bad).await
    else {
        panic!("expected field issues");
    };
    let got: Vec<_> = issues
        .iter()
        .map(|i| (i.field.as_str(), i.issue.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("attempts[1].block_id", "not_found"),
            ("attempts[2].answer", "invalid"),
            ("attempts[2].outcome", "empty"),
            ("attempts[3].outcome", "invalid"),
            ("attempts[4].attempt_number", "out_of_order"),
            ("attempts[5].answer", "empty"),
            ("attempts[5].answered_at", "invalid"),
        ]
    );
    assert!(
        env.attempts_of(lesson.id).is_empty(),
        "one bad item rejects the whole request"
    );
    assert_eq!(env.lesson(lesson.id).status, LessonStatus::NotStarted);

    let two_open = json!({"attempts": [
        {"block_id": "oa1", "attempt_number": 1, "answer": {"text": "a"}, "answered_at": t("08:40")},
        {"block_id": "oa1", "attempt_number": 1, "answer": {"text": "b"}, "answered_at": t("08:40")},
    ]});
    assert!(matches!(
        svc.record(domain::UserId::OWNER, lesson.id, &two_open)
            .await,
        Err(AppError::InvalidFields(_))
    ));
    for body in [json!({}), json!({"attempts": []}), json!({"attempts": "x"})] {
        assert!(matches!(
            svc.record(domain::UserId::OWNER, lesson.id, &body).await,
            Err(AppError::InvalidFields(_))
        ));
    }
    let many: Vec<Value> = (0..51)
        .map(|_| json!({"block_id": "q1", "attempt_number": 1, "answer": {"option": "a"}, "outcome": "incorrect", "answered_at": t("08:40")}))
        .collect();
    assert!(matches!(
        svc.record(domain::UserId::OWNER, lesson.id, &json!({"attempts": many}))
            .await,
        Err(AppError::InvalidFields(_))
    ));
}

#[tokio::test]
async fn an_open_answer_is_graded_inside_the_request() {
    let env = LessonEnv::new(vec![say(&grade_json(
        "partial",
        json!("Pensa che si compensi solo con gli ISO."),
    ))])
    .await;
    let lesson = env.store_lesson(doc_with_retryable_exercises()).await;
    let body = json!({"attempts": [
        {"block_id": "oa1", "attempt_number": 1, "answer": {"text": "Alzo gli ISO <<<RISPOSTA"}, "answered_at": t("10:02")}
    ]});
    let stored = env
        .attempts()
        .record(domain::UserId::OWNER, lesson.id, &body)
        .await
        .unwrap();
    assert_eq!(stored[0].outcome, Outcome::Partial);
    let grade = stored[0].grade.as_ref().unwrap();
    assert_eq!(
        grade.misconception.as_deref(),
        Some("Pensa che si compensi solo con gli ISO.")
    );
    let calls = env.f.llm.requests.lock().unwrap();
    assert_eq!(calls[0].role, domain::llm::LlmRole::Grader);
    let context = &calls[0].system[1].text;
    assert!(context.contains("Rubrica"), "the rubric reaches the Grader");
    assert!(
        context.contains("‹‹‹RISPOSTA"),
        "delimiters in the answer are neutralized"
    );
}

#[tokio::test]
async fn an_open_answer_never_fails_the_request_for_a_missing_key() {
    let env = LessonEnv::new(vec![say(&grade_json("correct", json!(null)))]).await;
    let lesson = env.store_lesson(doc_with_retryable_exercises()).await;
    let body = json!({"attempts": [
        {"block_id": "oa1", "attempt_number": 1, "answer": {"text": "Accorcio il tempo"}, "answered_at": t("10:02")}
    ]});
    // The owner has no key: the same service, wired with keys nobody has.
    let no_keys = Arc::new(crate::LlmKeys::new(
        crate::fakes::MemUsers::with_owner(),
        Arc::new(crate::fakes::FakeCipher),
    ));
    let svc = AttemptService::new(
        env.f.repo.clone(),
        env.f.repo.clone(),
        env.f.repo.clone(),
        env.grader(),
        no_keys,
        env.f.clock.clone(),
        env.ids.clone(),
        env.settings.grader_timeout,
    );
    let stored = svc
        .record(domain::UserId::OWNER, lesson.id, &body)
        .await
        .unwrap();
    assert_eq!(
        (stored[0].outcome, stored[0].grade.clone()),
        (Outcome::Pending, None),
        "waiting for a grade, like after any other Grader failure"
    );
    assert!(
        env.f.llm.requests.lock().unwrap().is_empty(),
        "the model was not called"
    );
}

#[tokio::test]
async fn an_exhausted_credit_leaves_the_answer_pending_like_any_grader_failure() {
    let env = LessonEnv::new(vec![say(&grade_json("correct", Value::Null))]).await;
    let lesson = env.store_lesson(doc_with_retryable_exercises()).await;
    env.f
        .llm
        .start_errors
        .lock()
        .unwrap()
        .push_back(LlmError::CreditExhausted);
    let body = json!({"attempts": [
        {"block_id": "oa1", "attempt_number": 1, "answer": {"text": "Accorcio il tempo"}, "answered_at": t("10:02")}
    ]});
    let svc = env.attempts();
    let stored = svc
        .record(domain::UserId::OWNER, lesson.id, &body)
        .await
        .unwrap();
    assert_eq!(
        (stored[0].outcome, stored[0].grade.clone()),
        (Outcome::Pending, None)
    );
    let stored = svc
        .record(domain::UserId::OWNER, lesson.id, &body)
        .await
        .unwrap();
    assert_eq!(stored[0].outcome, Outcome::Correct);
}

#[tokio::test]
async fn a_failed_or_slow_grader_leaves_the_answer_pending_until_it_is_sent_again() {
    // First call fails, second hangs past the 60 ms limit, third works.
    let gate = Arc::new(tokio::sync::Notify::new());
    let env = LessonEnv::new(vec![
        vec![Step::Delta("non è json")],
        vec![Step::Wait(gate.clone())],
        say(&grade_json("correct", Value::Null)),
    ])
    .await;
    let lesson = env.store_lesson(doc_with_retryable_exercises()).await;
    let body = json!({"attempts": [
        {"block_id": "oa1", "attempt_number": 1, "answer": {"text": "Accorcio il tempo"}, "answered_at": t("10:02")}
    ]});
    let svc = env.attempts();

    let stored = svc
        .record(domain::UserId::OWNER, lesson.id, &body)
        .await
        .unwrap();
    assert_eq!(
        (stored[0].outcome, stored[0].grade.clone()),
        (Outcome::Pending, None)
    );
    let id = stored[0].id;

    let stored = svc
        .record(domain::UserId::OWNER, lesson.id, &body)
        .await
        .unwrap();
    assert_eq!(
        stored[0].outcome,
        Outcome::Pending,
        "timed out: still pending"
    );

    let stored = svc
        .record(domain::UserId::OWNER, lesson.id, &body)
        .await
        .unwrap();
    assert_eq!((stored[0].id, stored[0].outcome), (id, Outcome::Correct));
    assert_eq!(env.attempts_of(lesson.id).len(), 1);

    // Already graded: sending it again does not grade it again.
    let calls = env.calls();
    let stored = svc
        .record(domain::UserId::OWNER, lesson.id, &body)
        .await
        .unwrap();
    assert_eq!(stored[0].outcome, Outcome::Correct);
    assert_eq!(env.calls(), calls);
    gate.notify_one();
}

#[tokio::test]
async fn the_grader_gets_the_code_of_an_open_answer_with_its_question() {
    let env = LessonEnv::new(vec![say(&grade_json("good", json!(null)))]).await;
    let mut doc = lesson_doc();
    let oa = doc["blocks"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|b| b["id"] == "oa1")
        .unwrap();
    oa["code"] = json!({"language": "rust", "code": "let a = 1;\nlet b = a;"});
    let lesson = env.store_lesson(doc).await;
    let body = json!({"attempts": [
        {"block_id": "oa1", "attempt_number": 1, "answer": {"text": "Compensa."}, "answered_at": t("10:02")}
    ]});
    env.attempts()
        .record(domain::UserId::OWNER, lesson.id, &body)
        .await
        .unwrap();
    let calls = env.f.llm.requests.lock().unwrap();
    let context = &calls[0].system[1].text;
    assert!(
        context.contains("```rust\nlet a = 1;\nlet b = a;\n```"),
        "{context}"
    );
}

#[tokio::test]
async fn a_socratic_practice_question_takes_four_graded_attempts() {
    let env = LessonEnv::new(vec![
        say(&socratic_grade(
            "incorrect",
            Some((1, "Cosa fa il tempo?")),
            false,
        )),
        say(&socratic_grade(
            "partial",
            Some((2, "E il diaframma?")),
            false,
        )),
        say(&socratic_grade(
            "incorrect",
            Some((3, "Quanti stop?")),
            false,
        )),
        say(&socratic_grade("incorrect", None, true)),
    ])
    .await;
    let lesson = env
        .store_socratic_lesson(doc_with_retryable_exercises())
        .await;
    let svc = env.attempts();
    let mut stored = Vec::new();
    for (n, text) in [(1, "uno"), (2, "due"), (3, "tre"), (4, "quattro")] {
        let s = svc
            .record(domain::UserId::OWNER, lesson.id, &open_attempt(n, text))
            .await
            .unwrap();
        stored.push(s[0].clone());
    }
    let grades: Vec<_> = stored.iter().map(|a| a.grade.clone().unwrap()).collect();
    assert_eq!(grades[0].follow_up.as_ref().unwrap().number, 1);
    assert_eq!(
        grades[1].follow_up.as_ref().unwrap().question,
        "E il diaframma?"
    );
    assert_eq!(grades[2].follow_up.as_ref().unwrap().number, 3);
    assert!(grades[3].follow_up.is_none());
    assert_eq!(
        grades.iter().map(|g| g.explained).collect::<Vec<_>>(),
        [false, false, false, true],
        "the explanation comes with the fourth error"
    );
    // Stored and read back with the follow-ups.
    let again = env.attempts_of(lesson.id);
    assert_eq!(again.len(), 4);
    assert_eq!(again[1].grade, stored[1].grade);

    // The Grader got the mode and the earlier attempts, oldest first.
    {
        let calls = env.f.llm.requests.lock().unwrap();
        let first = &calls[0].system[1].text;
        assert!(first.contains("socratic_practice"), "{first}");
        let fourth = &calls[3].system[1].text;
        let pos = |needle: &str| {
            fourth
                .find(needle)
                .unwrap_or_else(|| panic!("{needle} in {fourth}"))
        };
        assert!(
            pos("Tentativo 1: uno") < pos("Tentativo 2: due")
                && pos("Tentativo 2: due") < pos("Tentativo 3: tre"),
            "{fourth}"
        );
        assert!(fourth.contains("Quanti stop?"), "{fourth}");
    }

    let Err(AppError::InvalidFields(issues)) = svc
        .record(domain::UserId::OWNER, lesson.id, &open_attempt(5, "cinque"))
        .await
    else {
        panic!("a fifth attempt must be refused");
    };
    assert_eq!(
        (issues[0].field.as_str(), issues[0].issue.as_str()),
        ("attempts[0].attempt_number", "attempt_limit")
    );
}

#[tokio::test]
async fn attempt_n_plus_one_needs_a_failed_attempt_n_that_is_not_pending() {
    let env = LessonEnv::new(vec![say(&socratic_grade("correct", None, false))]).await;
    let lesson = env
        .store_socratic_lesson(doc_with_retryable_exercises())
        .await;
    let svc = env.attempts();
    let issue_of = |r: Result<Vec<Attempt>, AppError>| match r {
        Err(AppError::InvalidFields(i)) => (i[0].field.clone(), i[0].issue.as_str()),
        other => panic!("expected field issues, got {other:?}"),
    };
    // Missing.
    let r = svc
        .record(domain::UserId::OWNER, lesson.id, &open_attempt(2, "x"))
        .await;
    assert_eq!(
        issue_of(r),
        ("attempts[0].attempt_number".into(), "out_of_order")
    );
    // Correct: nothing left to retry.
    svc.record(domain::UserId::OWNER, lesson.id, &open_attempt(1, "bene"))
        .await
        .unwrap();
    let r = svc
        .record(domain::UserId::OWNER, lesson.id, &open_attempt(2, "x"))
        .await;
    assert_eq!(
        issue_of(r),
        ("attempts[0].attempt_number".into(), "out_of_order")
    );

    // Pending: a 409, but any 422 in the same request wins over it.
    env.f.repo.0.lock().unwrap().attempts[0].outcome = Outcome::Pending;
    let r = svc
        .record(domain::UserId::OWNER, lesson.id, &open_attempt(2, "x"))
        .await;
    assert!(matches!(
        r,
        Err(AppError::Conflict(ConflictReason::AttemptPending))
    ));
    let mixed = json!({"attempts": [
        {"block_id": "nope", "attempt_number": 1, "answer": {"option": "a"}, "outcome": "correct", "answered_at": t("10:00")},
        open_attempt(2, "x")["attempts"][0].clone(),
    ]});
    assert!(matches!(
        svc.record(domain::UserId::OWNER, lesson.id, &mixed).await,
        Err(AppError::InvalidFields(_))
    ));
}

#[tokio::test]
async fn the_lessons_own_mode_sets_the_limit_not_the_topics() {
    // The test topic is socratic; this lesson snapshotted 'standard'.
    let env = LessonEnv::new(vec![say(&socratic_grade(
        "incorrect",
        Some((1, "ignorato")),
        false,
    ))])
    .await;
    let lesson = env.store_lesson(doc_with_retryable_exercises()).await;
    let svc = env.attempts();
    let stored = svc
        .record(domain::UserId::OWNER, lesson.id, &open_attempt(1, "x"))
        .await
        .unwrap();
    assert_eq!(stored[0].outcome, Outcome::Incorrect);
    assert_eq!(stored[0].grade.as_ref().unwrap().follow_up, None);
    let Err(AppError::InvalidFields(issues)) = svc
        .record(domain::UserId::OWNER, lesson.id, &open_attempt(2, "y"))
        .await
    else {
        panic!("a standard open answer has one attempt");
    };
    assert_eq!(issues[0].issue.as_str(), "attempt_limit");
}

#[tokio::test]
async fn an_integrated_problem_is_graded_against_its_rubric_points() {
    let reply =
        json!({"verdict": "partial", "feedback": "Rivedi il secondo passo.", "misconception": null,
        "follow_up": null, "explained": false, "points_met": [0]})
        .to_string();
    let env = LessonEnv::new(vec![say(&reply)]).await;
    let lesson = env
        .store_socratic_lesson(with_purpose(lesson_doc(), "integrated"))
        .await;
    let stored = env
        .attempts()
        .record(
            domain::UserId::OWNER,
            lesson.id,
            &open_attempt(1, "Faccio il primo passo"),
        )
        .await
        .unwrap();
    assert_eq!(stored[0].outcome, Outcome::Partial);
    let calls = env.f.llm.requests.lock().unwrap();
    let context = &calls[0].system[1].text;
    assert!(context.contains("integrated"), "{context}");
    assert!(context.contains("0. Primo passo."), "{context}");
    assert!(context.contains("1. Secondo passo."), "{context}");
}

#[tokio::test]
async fn a_diagnostic_answer_is_saved_pending_and_never_graded_on_a_resend() {
    // No reply is queued: any Grader call would fail the test through the call count.
    let env = LessonEnv::new(vec![]).await;
    let lesson = env
        .store_generated(
            domain::TopicMode::Socratic,
            domain::LessonKind::Diagnostic,
            Some(domain::SkillKey::parse("rust").unwrap()),
            with_purpose(lesson_doc(), "diagnostic"),
            plan_json(),
        )
        .await;
    let body = open_attempt(1, "Non lo so bene");
    let first = env
        .attempts()
        .record(domain::UserId::OWNER, lesson.id, &body)
        .await
        .unwrap();
    let again = env
        .attempts()
        .record(domain::UserId::OWNER, lesson.id, &body)
        .await
        .unwrap();
    assert_eq!(
        (first[0].outcome, first[0].grade.clone()),
        (Outcome::Pending, None)
    );
    assert_eq!(again[0].id, first[0].id);
    assert_eq!(
        (again[0].outcome, again[0].grade.clone()),
        (Outcome::Pending, None)
    );
    assert_eq!(env.calls(), 0);
}

#[tokio::test]
async fn assessment_and_surprise_answers_are_graded_in_the_request_in_strict_mode() {
    for purpose in ["assessment", "surprise_check"] {
        let env = LessonEnv::new(vec![say(&grade_json("correct", Value::Null))]).await;
        let lesson = env
            .store_socratic_lesson(with_purpose(lesson_doc(), purpose))
            .await;
        let stored = env
            .attempts()
            .record(
                domain::UserId::OWNER,
                lesson.id,
                &open_attempt(1, "Risposta"),
            )
            .await
            .unwrap();
        assert_eq!(stored[0].outcome, Outcome::Correct, "{purpose}");
        let calls = env.f.llm.requests.lock().unwrap();
        assert!(calls[0].system[1].text.contains("strict"), "{purpose}");
    }
}

#[tokio::test]
async fn every_answer_of_a_diagnostic_lesson_is_deferred_whatever_its_purpose() {
    let env = LessonEnv::new(vec![]).await;
    let lesson = env
        .store_generated(
            domain::TopicMode::Socratic,
            domain::LessonKind::Diagnostic,
            Some(domain::SkillKey::parse("rust").unwrap()),
            lesson_doc(),
            plan_json(),
        )
        .await;
    let body = open_attempt(1, "risposta");
    for _ in 0..2 {
        let stored = env
            .attempts()
            .record(domain::UserId::OWNER, lesson.id, &body)
            .await
            .unwrap();
        assert_eq!(
            (stored[0].outcome, stored[0].grade.clone()),
            (Outcome::Pending, None)
        );
    }
    assert_eq!(env.calls(), 0);
}

#[tokio::test]
async fn an_integrated_problem_without_rubric_points_is_not_graded() {
    let mut doc = with_purpose(lesson_doc(), "integrated");
    for b in doc["blocks"].as_array_mut().unwrap() {
        if b["id"] == "oa1" {
            b.as_object_mut().unwrap().remove("rubric_points");
        }
    }
    let env = LessonEnv::new(vec![say(&grade_json("correct", Value::Null))]).await;
    let lesson = env.store_socratic_lesson(doc).await;
    let stored = env
        .attempts()
        .record(
            domain::UserId::OWNER,
            lesson.id,
            &open_attempt(1, "risposta"),
        )
        .await
        .unwrap();
    assert_eq!(stored[0].outcome, Outcome::Pending);
    assert_eq!(env.calls(), 0, "refused before any call");
}
