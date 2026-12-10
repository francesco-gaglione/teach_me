use super::*;

// ----------------------------------------------------------- generation

#[tokio::test]
async fn a_valid_document_at_the_first_try_is_saved_with_its_extras() {
    let env = LessonEnv::new(vec![
        say(&plan_json().to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await;
    let job = env.generate().await;

    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let lesson_id = match job.result {
        Some(JobResult::LessonGeneration {
            lesson_id,
            lesson_number,
        }) => {
            assert_eq!(lesson_number, 1);
            lesson_id
        }
        other => panic!("unexpected result {other:?}"),
    };
    let lesson = env.lesson(lesson_id);
    assert_eq!(lesson.status, LessonStatus::NotStarted);
    assert_eq!(
        (
            lesson.number,
            lesson.mission_version,
            lesson.catalog_version
        ),
        (1, 1, 1)
    );
    assert_eq!(lesson.title, "Esposizione: diaframma, tempo e ISO");

    let (document, plan, requests): (Value, Value, Vec<ComponentRequest>) = {
        let s = env.f.repo.0.lock().unwrap();
        let row = &s.lessons[0];
        (row.document.clone(), row.plan.clone(), row.requests.clone())
    };
    // The model's URL never reaches the learner: the Resource's does.
    assert_eq!(document["sources"][0]["url"], "https://a.example/exposure");
    assert_eq!(document["sources"][1]["url"], "https://b.example/stops");
    assert!(
        document.to_string().contains("rubric"),
        "the stored document is complete"
    );
    assert_eq!(plan["objective"], plan_json()["objective"]);
    assert_eq!(requests.len(), 1);
    assert_eq!(
        (requests[0].block_id.as_str(), requests[0].wanted.as_str()),
        ("mc_sim", "exposure_simulator")
    );
    assert_eq!(requests[0].fallback.as_array().unwrap().len(), 2);

    assert_eq!(env.steps(), ["planning", "writing", "checking", "saving"]);
    let calls = env.f.llm.requests.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].role, domain::llm::LlmRole::Planner);
    assert_eq!(calls[1].role, domain::llm::LlmRole::Generator);
    for call in calls.iter() {
        assert_eq!(call.system.len(), 2);
        assert!(call.system[0].cache_breakpoint);
        assert_eq!(call.messages.len(), 1);
        assert_eq!(call.messages[0].role, R::User);
    }
    assert!(matches!(calls[0].output, OutputFormat::JsonSchema { .. }));
    assert_eq!(
        calls[1].output,
        OutputFormat::Text,
        "the document is emulated JSON text"
    );
    // The community was not offered to the Planner; the knowledge sources were.
    let planner_context = &calls[0].system[1].text;
    assert!(planner_context.contains(&Uuid::from_u128(RESOURCE).to_string()));
    assert!(!planner_context.contains(&Uuid::from_u128(COMMUNITY).to_string()));
    // The Generator sees the plan and only the plan's sources.
    assert!(calls[1].system[1].text.contains("[PRIMARIA]"));
    // Both roles read the mission's starting point.
    for call in calls.iter() {
        assert!(
            call.system[1].text.contains(
                "Punto di partenza: Fotografo da due anni in automatico, mai con soggetti in movimento\n"
            ),
            "{}",
            call.system[1].text
        );
    }
    // No placeholder is left over, and a topic without records says so.
    for call in calls.iter() {
        assert!(
            !call.system[1].text.contains("{{"),
            "{}",
            call.system[1].text
        );
    }
    assert!(
        calls[1].system[1]
            .text
            .contains("(record attivi)\nNessuno.\n"),
        "{}",
        calls[1].system[1].text
    );
}

#[tokio::test]
async fn needed_ideas_reaches_neither_the_stored_plan_nor_the_generator() {
    let mut plan = plan_json();
    plan["needed_ideas"] = json!([
        {"idea": "Cos'è l'esposizione", "coverage": "record"},
        {"idea": "SENTINELLA_IDEA_PLANNER", "coverage": "support_concept"}
    ]);
    let env = LessonEnv::new(vec![say(&plan.to_string()), say(&lesson_doc().to_string())]).await;
    let job = env.generate().await;

    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let stored = env.f.repo.0.lock().unwrap().lessons[0].plan.clone();
    assert!(stored.get("needed_ideas").is_none(), "{stored}");
    assert_eq!(stored["objective"], plan_json()["objective"]);
    let calls = env.f.llm.requests.lock().unwrap();
    assert_eq!(
        calls.len(),
        2,
        "no repair: the schema does not reject the field"
    );
    assert_eq!(calls[1].role, domain::llm::LlmRole::Generator);
    for block in &calls[1].system {
        assert!(
            !block.text.contains("SENTINELLA_IDEA_PLANNER"),
            "{}",
            block.text
        );
        assert!(!block.text.contains("needed_ideas"), "{}", block.text);
    }
    for message in &calls[1].messages {
        let text = format!("{message:?}");
        assert!(!text.contains("SENTINELLA_IDEA_PLANNER"), "{text}");
    }
}

#[tokio::test]
async fn a_mission_without_starting_point_reaches_planner_and_generator_as_undeclared() {
    let env = LessonEnv::new(vec![
        say(&plan_json().to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await;
    {
        // A mission saved before contract v1.2.
        let mut s = env.f.repo.0.lock().unwrap();
        let m = &mut s.missions[0];
        m.content = MissionContent::parse_stored(
            m.content.why(),
            None,
            m.content.success_criteria(),
            &[],
            &[],
        )
        .unwrap();
    }
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let calls = env.f.llm.requests.lock().unwrap();
    assert_eq!(calls.len(), 2);
    for call in calls.iter() {
        let context = &call.system[1].text;
        assert!(
            context.contains("Punto di partenza: non dichiarato\n"),
            "{context}"
        );
        assert!(!context.contains("{{"), "{context}");
    }
}

#[tokio::test]
async fn the_generator_sees_the_plan_by_basis_and_the_active_records() {
    let mut plan = plan_json();
    plan["prerequisites"] = json!([
        {"statement": "Sa cos'è la luce", "basis": "general", "record_numbers": []},
        {"statement": "Conosce il diaframma", "basis": "record", "record_numbers": [2]}
    ]);
    let env = LessonEnv::new(vec![say(&plan.to_string()), say(&lesson_doc().to_string())]).await;
    let earlier = env.store_lesson(lesson_doc()).await;
    {
        let topic = env.f.topic;
        let mut s = env.f.repo.0.lock().unwrap();
        for (n, status) in [(1, RecordStatus::Superseded), (2, RecordStatus::Active)] {
            s.records.push(LearningRecord {
                skill_key: None,
                id: LearningRecordId::new(Uuid::from_u128(0x90 + u128::from(n))),
                topic_id: topic,
                number: n,
                kind: RecordKind::Demonstrated,
                title: format!("Record {n}"),
                body: "Spiega il diaframma.".into(),
                evidence: "e".into(),
                status,
                superseded_by: None,
                lesson_id: earlier.id,
                created_at: datetime!(2026-11-08 10:00 UTC),
            });
        }
    }
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);

    let calls = env.f.llm.requests.lock().unwrap();
    let generator = &calls[1].system[1].text;
    assert!(!generator.contains("{{"), "{generator}");
    for line in [
        "Prerequisiti da richiamare (nessuna prova: serve la sezione di richiamo):\n- Sa cos'è la luce\n",
        "Prerequisiti dichiarati dalla persona (nessuna sezione, richiamo di una clausola):\n- nessuno\n",
        "Prerequisiti dimostrati (non si ripassano):\n- Conosce il diaframma [record 2]\n",
        "1. Stop: Uno stop raddoppia o dimezza la luce.\n   Esempio: ",
        "(record attivi)\n- [2] (demonstrated, lezione 1) Record 2: Spiega il diaframma.\n",
    ] {
        assert!(generator.contains(line), "{line}\n---\n{generator}");
    }
    // Only active records are shown.
    assert!(!generator.contains("[1] (demonstrated"), "{generator}");
}

#[tokio::test]
async fn an_invalid_document_is_repaired_with_the_same_system_blocks() {
    let mut broken = lesson_doc();
    broken["sources"][0]["resource_id"] = json!(Uuid::from_u128(0x999).to_string());
    let env = LessonEnv::new(vec![
        say(&plan_json().to_string()),
        say(&format!("Ecco la lezione:\n```json\n{broken}\n```")),
        say(&lesson_doc().to_string()),
    ])
    .await;
    let job = env.generate().await;

    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_eq!(env.lesson_rows(), 1);
    assert_eq!(env.calls(), 3);
    let calls = env.f.llm.requests.lock().unwrap();
    assert_eq!(calls[2].trace_label, "generator.repair");
    assert_eq!(
        calls[2].system, calls[1].system,
        "same blocks: the cache is reused"
    );
    let message = match &calls[2].messages[..] {
        [m] => format!("{:?}", m.parts),
        other => panic!("one user message expected, got {other:?}"),
    };
    assert!(message.contains("unknown_resource"), "{message}");
    assert!(message.contains("/sources/0/resource_id"), "{message}");
    drop(calls);
    let repair_steps: Vec<_> = env
        .f
        .events
        .snapshot()
        .into_iter()
        .filter_map(|e| match e.payload {
            domain::TopicEventPayload::JobUpdated(j) => j.progress,
            _ => None,
        })
        .filter(|p| p.message.as_deref() == Some("Correggo la lezione"))
        .collect();
    assert_eq!(repair_steps[0].step, "writing");
    assert_eq!(repair_steps[0].done, Some(2));
}

#[tokio::test]
async fn a_valid_document_without_warnings_costs_no_extra_call() {
    let env = LessonEnv::new(vec![
        say(&plan_json().to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_eq!(env.calls(), 2);
    assert!(warning_codes(&env).is_empty());
}

#[tokio::test]
async fn a_better_improvement_is_kept() {
    let env = LessonEnv::new(vec![
        say(&plan_json().to_string()),
        say(&doc_with_warning().to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_eq!(env.calls(), 3);
    assert_eq!(
        env.f.llm.requests.lock().unwrap()[2].trace_label,
        "generator.improve"
    );
    assert!(warning_codes(&env).is_empty());
    let id = env.f.repo.0.lock().unwrap().lessons[0].lesson.id;
    let stored = env.f.repo.0.lock().unwrap().lessons[0].document.clone();
    assert!(
        stored["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|b| b["id"] != "w1"),
        "{id}"
    );
}

#[tokio::test]
async fn a_worse_or_invalid_improvement_keeps_the_first_document() {
    for second in [doc_with_warning().to_string(), "non è json".to_owned()] {
        let env = LessonEnv::new(vec![
            say(&plan_json().to_string()),
            say(&doc_with_warning().to_string()),
            say(&second),
        ])
        .await;
        let job = env.generate().await;
        assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
        assert_eq!(env.calls(), 3, "one improvement only");
        assert_eq!(warning_codes(&env), ["consecutive_code_blocks"]);
    }
}

#[tokio::test]
async fn a_failed_improvement_call_does_not_fail_the_job() {
    // The script ends after the document: the next call errors.
    let env = LessonEnv::new(vec![
        say(&plan_json().to_string()),
        say(&doc_with_warning().to_string()),
    ])
    .await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_eq!(warning_codes(&env), ["consecutive_code_blocks"]);
}

#[tokio::test]
async fn warnings_do_not_take_attempts_from_the_errors() {
    let mut broken = lesson_doc();
    broken["sources"][0]["resource_id"] = json!(Uuid::from_u128(0x999).to_string());
    // Invalid, then valid with a warning: the improvement fits (3 documents).
    let env = LessonEnv::new(vec![
        say(&plan_json().to_string()),
        say(&broken.to_string()),
        say(&doc_with_warning().to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_eq!(env.calls(), 4);
    assert!(warning_codes(&env).is_empty());

    // Two invalid, then valid with a warning: no attempt left, kept as it is.
    let env = LessonEnv::new(vec![
        say(&plan_json().to_string()),
        say(&broken.to_string()),
        say(&broken.to_string()),
        say(&doc_with_warning().to_string()),
    ])
    .await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    assert_eq!(env.calls(), 4);
    assert_eq!(warning_codes(&env), ["consecutive_code_blocks"]);
}

#[tokio::test]
async fn a_source_that_is_not_usable_cannot_be_cited() {
    // The community resource exists in the topic but was never offered.
    let mut doc = lesson_doc();
    doc["sources"][0]["resource_id"] = json!(Uuid::from_u128(COMMUNITY).to_string());
    let env = LessonEnv::new(vec![
        say(&plan_json().to_string()),
        say(&doc.to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let calls = env.f.llm.requests.lock().unwrap();
    assert!(format!("{:?}", calls[2].messages).contains("unknown_resource"));
}

#[tokio::test]
async fn a_truncated_or_refused_answer_is_an_upstream_failure_not_a_repair() {
    // The Generator hits the token limit: the JSON is cut, repairing is useless.
    let env = LessonEnv::new(vec![
        say(&plan_json().to_string()),
        cut_short("{\"title\": \"a metà", StopReason::MaxTokens),
    ])
    .await;
    let job = env.generate().await;
    assert_eq!(job.error.unwrap().code, JobErrorCode::UpstreamFailed);
    assert_eq!(env.calls(), 2);
    assert_eq!(env.lesson_rows(), 0);

    // The Planner refuses.
    let env = LessonEnv::new(vec![cut_short("", StopReason::Refusal)]).await;
    let job = env.generate().await;
    assert_eq!(job.error.unwrap().code, JobErrorCode::UpstreamFailed);
    assert_eq!(env.calls(), 1);

    // A repair that is cut short fails the same way.
    let env = LessonEnv::new(vec![
        say(&plan_json().to_string()),
        say("{\"blocks\": []}"),
        cut_short("{\"title\"", StopReason::MaxTokens),
    ])
    .await;
    let job = env.generate().await;
    assert_eq!(job.error.unwrap().code, JobErrorCode::UpstreamFailed);
    assert_eq!(env.calls(), 3);

    // The Recorder too: nothing is stored.
    let env = LessonEnv::new(vec![cut_short("{\"records\": [", StopReason::MaxTokens)]).await;
    let lesson = env.store_lesson(lesson_doc()).await;
    answer_q1_right(&env, &lesson).await;
    let job = completed(&env, &lesson).await;
    assert_eq!(job.error.unwrap().code, JobErrorCode::UpstreamFailed);
    assert_eq!(env.calls(), 1);
    assert!(env.f.repo.0.lock().unwrap().completions.is_empty());
}

#[tokio::test]
async fn three_invalid_documents_fail_the_job_with_invalid_output() {
    let env = LessonEnv::new(vec![
        say(&plan_json().to_string()),
        say("{\"title\": 1}"),
        say("non è nemmeno json"),
        say("{\"blocks\": []}"),
    ])
    .await;
    let job = env.generate().await;

    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(job.error.unwrap().code, JobErrorCode::InvalidOutput);
    assert_eq!(env.calls(), 4, "planner + 3 documents, no fourth");
    assert_eq!(env.lesson_rows(), 0);
    assert!(env.steps().contains(&"checking".to_owned()));
}

fn empty_plan() -> Value {
    let mut p = plan_json();
    p["title"] = json!("");
    p["objective"] = json!("");
    p["why_now"] = json!("");
    p["concepts"] = json!([]);
    p["exercises"] = json!([]);
    p
}

#[tokio::test]
async fn an_empty_plan_is_asked_again_with_the_same_request_without_a_repair() {
    let env = LessonEnv::new(vec![
        say(&empty_plan().to_string()),
        say(&plan_json().to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let calls = env.f.llm.requests.lock().unwrap();
    assert_eq!(calls[0].trace_label, "planner.plan");
    assert_eq!(calls[1].trace_label, "planner.retry");
    assert_eq!(
        format!("{:?}", calls[1].messages),
        format!("{:?}", calls[0].messages)
    );
    assert_eq!(calls[1].system.len(), calls[0].system.len());
    assert_ne!(calls[2].trace_label, "planner.repair");
}

#[tokio::test]
async fn two_empty_plans_are_followed_by_a_second_resend_before_any_repair() {
    let env = LessonEnv::new(vec![
        say(&empty_plan().to_string()),
        say(&empty_plan().to_string()),
        say(&plan_json().to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let calls = env.f.llm.requests.lock().unwrap();
    let labels: Vec<_> = calls.iter().take(3).map(|c| c.trace_label).collect();
    assert_eq!(labels, ["planner.plan", "planner.retry", "planner.retry"]);
    assert_eq!(
        format!("{:?}", calls[2].messages),
        format!("{:?}", calls[0].messages)
    );
    assert!(calls.iter().all(|c| c.trace_label != "planner.repair"));
}

#[tokio::test]
async fn three_empty_plans_go_to_one_last_repair() {
    let env = LessonEnv::new(vec![
        say(&empty_plan().to_string()),
        say(&empty_plan().to_string()),
        say(&empty_plan().to_string()),
        say(&plan_json().to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    {
        let calls = env.f.llm.requests.lock().unwrap();
        let labels: Vec<_> = calls.iter().take(4).map(|c| c.trace_label).collect();
        assert_eq!(
            labels,
            [
                "planner.plan",
                "planner.retry",
                "planner.retry",
                "planner.repair"
            ]
        );
    }

    // Still empty after the repair: rejected, nothing more is asked.
    let env = LessonEnv::new(vec![
        say(&empty_plan().to_string()),
        say(&empty_plan().to_string()),
        say(&empty_plan().to_string()),
        say(&empty_plan().to_string()),
    ])
    .await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(job.error.unwrap().code, JobErrorCode::InvalidOutput);
    assert_eq!(env.calls(), 4);
}

#[tokio::test]
async fn a_non_empty_invalid_retry_answer_goes_to_the_repair() {
    let mut bad = plan_json();
    bad["primary_source_id"] = json!(Uuid::from_u128(COMMUNITY).to_string());
    let env = LessonEnv::new(vec![
        say(&empty_plan().to_string()),
        say(&bad.to_string()),
        say(&plan_json().to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let calls = env.f.llm.requests.lock().unwrap();
    let labels: Vec<_> = calls.iter().take(3).map(|c| c.trace_label).collect();
    assert_eq!(labels, ["planner.plan", "planner.retry", "planner.repair"]);
}

#[tokio::test]
async fn a_non_empty_invalid_plan_goes_straight_to_the_repair() {
    let mut bad = plan_json();
    bad["primary_source_id"] = json!(Uuid::from_u128(COMMUNITY).to_string());
    let env = LessonEnv::new(vec![
        say(&bad.to_string()),
        say(&plan_json().to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let calls = env.f.llm.requests.lock().unwrap();
    assert_eq!(calls[1].trace_label, "planner.repair");
    assert!(calls.iter().all(|c| c.trace_label != "planner.retry"));
}

#[tokio::test]
async fn a_plan_with_invented_references_is_repaired_once_then_rejected() {
    let mut bad = plan_json();
    bad["primary_source_id"] = json!(Uuid::from_u128(COMMUNITY).to_string());
    let env = LessonEnv::new(vec![
        say(&bad.to_string()),
        say(&plan_json().to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    {
        let calls = env.f.llm.requests.lock().unwrap();
        assert_eq!(calls[1].trace_label, "planner.repair");
        assert!(format!("{:?}", calls[1].messages).contains("primary_source_id"));
    }

    let env = LessonEnv::new(vec![say(&bad.to_string()), say(&bad.to_string())]).await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(job.error.unwrap().code, JobErrorCode::InvalidOutput);
    assert_eq!(env.calls(), 2, "the Generator is never called");
}

#[tokio::test]
async fn without_a_usable_source_the_planner_is_not_called() {
    let env = LessonEnv::new(vec![]).await;
    env.f.repo.0.lock().unwrap().resources[0]
        .1
        .resources
        .clear();
    let job = env.generate().await;
    assert_eq!(job.error.unwrap().code, JobErrorCode::InvalidOutput);
    assert_eq!(env.calls(), 0);
}

#[tokio::test]
async fn a_storage_failure_while_saving_leaves_no_lesson_and_fails_the_job() {
    let env = LessonEnv::new(vec![
        say(&plan_json().to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await;
    env.f.repo.0.lock().unwrap().fail_learning_writes = true;
    let job = env.generate().await;
    assert_eq!(job.error.unwrap().code, JobErrorCode::Internal);
    assert_eq!(env.lesson_rows(), 0);
}

#[tokio::test]
async fn a_generation_run_again_after_a_crash_does_not_write_a_second_lesson() {
    let env = LessonEnv::new(vec![
        say(&plan_json().to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded);
    // The backend died after saving but before the job was marked done.
    {
        let mut s = env.f.repo.0.lock().unwrap();
        let j = s.jobs.iter_mut().find(|j| j.id == job.id).unwrap();
        j.status = JobStatus::Queued;
        j.result = None;
        j.finished_at = None;
    }
    assert!(env.runner().run_next().await.unwrap());
    assert_eq!(env.lesson_rows(), 1);
    assert_eq!(env.calls(), 2, "no new model calls");
    assert_eq!(env.job(job.id).status, JobStatus::Succeeded);
}

#[tokio::test]
async fn generation_needs_a_ready_topic_and_no_active_generation() {
    let env = LessonEnv::new(vec![]).await;
    env.lessons()
        .request_generation(domain::UserId::OWNER, env.f.topic)
        .await
        .unwrap();
    assert!(matches!(
        env.lessons()
            .request_generation(domain::UserId::OWNER, env.f.topic)
            .await,
        Err(AppError::Conflict(ConflictReason::JobActive))
    ));
    env.f.repo.0.lock().unwrap().topics[0].state = TopicState::Researching;
    assert!(matches!(
        env.lessons()
            .request_generation(domain::UserId::OWNER, env.f.topic)
            .await,
        Err(AppError::Conflict(ConflictReason::TopicNotReady))
    ));
}

// ----------------------------------------------------------- skills

pub(super) fn skill_tree() -> domain::SkillTree {
    let title = domain::TopicTitle::parse("Fotografia").unwrap();
    let draft = |k: &str| domain::SkillDraft {
        key: k.into(),
        name: format!("Abilità {k}"),
        description: "Sa fare\nla cosa.".into(),
    };
    domain::SkillTree::flat(
        &title,
        ["stop", "tempo", "diaframma", "iso"].map(draft).to_vec(),
    )
    .unwrap()
}

pub(super) fn with_skill_keys(mut plan: Value, keys: &[&str]) -> Value {
    for (i, c) in plan["concepts"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        c["skill_key"] = keys.get(i).map_or(Value::Null, |k| json!(k));
    }
    plan
}

impl LessonEnv {
    pub(super) async fn with_skills(self, tree: &domain::SkillTree) -> Self {
        use domain::SkillRepository;
        self.f
            .repo
            .replace_tree(domain::UserId::OWNER, self.f.topic, tree.branches())
            .await
            .unwrap();
        self
    }
}

#[tokio::test]
async fn the_planner_sees_the_skills_and_the_chosen_keys_are_saved_with_the_plan() {
    let plan = with_skill_keys(plan_json(), &["stop", "stop", "tempo", "diaframma"]);
    let env = LessonEnv::new(vec![
        say(&plan.to_string()),
        say(&skilled_doc("stop").to_string()),
    ])
    .await
    .with_skills(&skill_tree())
    .await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    {
        let calls = env.f.llm.requests.lock().unwrap();
        let context = &calls[0].system[1].text;
        assert!(
            context
                .contains("Struttura: piatta\n- [stop] Abilità stop: Sa fare la cosa.\n- [tempo]"),
            "{context}"
        );
        assert!(!context.contains("Ramo ["));
        assert!(!context.contains("{{"));
    }
    let stored = env.f.repo.0.lock().unwrap().lessons[0].plan.clone();
    let keys: Vec<&str> = stored["concepts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["skill_key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["stop", "stop", "tempo", "diaframma"]);
}

#[tokio::test]
async fn a_topic_without_skills_says_none_and_needs_null_keys() {
    let env = LessonEnv::new(vec![
        say(&plan_json().to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    {
        let calls = env.f.llm.requests.lock().unwrap();
        assert!(
            calls[0].system[1].text.contains("## Abilità dell'argomento (ogni concetto ne allena una: copia la chiave tra parentesi quadre)\nNessuna.\n"),
            "{}",
            calls[0].system[1].text
        );
    }

    // A key where there are no skills is repaired to null, once.
    let wrong = with_skill_keys(plan_json(), &["stop", "stop", "stop", "stop"]);
    let env = LessonEnv::new(vec![
        say(&wrong.to_string()),
        say(&with_skill_keys(plan_json(), &[]).to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let calls = env.f.llm.requests.lock().unwrap();
    assert_eq!(calls[1].trace_label, "planner.repair");
    assert!(format!("{:?}", calls[1].messages).contains("concepts[0].skill_key"));
}

#[tokio::test]
async fn a_wrong_skill_key_is_repaired_once_then_rejected() {
    // A key that is not a skill: the model must pick one from the list.
    let bad = with_skill_keys(plan_json(), &["stop", "inventata", "tempo", "iso"]);
    let good = with_skill_keys(plan_json(), &["stop", "stop", "tempo", "iso"]);
    let env = LessonEnv::new(vec![
        say(&bad.to_string()),
        say(&good.to_string()),
        say(&skilled_doc("stop").to_string()),
    ])
    .await
    .with_skills(&skill_tree())
    .await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    {
        let calls = env.f.llm.requests.lock().unwrap();
        assert_eq!(calls[1].trace_label, "planner.repair");
        assert!(format!("{:?}", calls[1].messages).contains("- concepts[1].skill_key:"));
    }

    // Null with skills (and a branch key) still wrong after the repair: invalid output.
    let nulls = with_skill_keys(plan_json(), &[]);
    let env = LessonEnv::new(vec![say(&nulls.to_string()), say(&nulls.to_string())])
        .await
        .with_skills(&skill_tree())
        .await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(job.error.unwrap().code, JobErrorCode::InvalidOutput);
    assert_eq!(env.calls(), 2);
}

// ------------------------------------------------- socratic inputs (#14)

#[tokio::test]
async fn a_lesson_without_skills_gets_the_generator_context_it_always_had() {
    let env = LessonEnv::new(vec![
        say(&plan_json().to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await;
    // A topic as created: its tutoring mode is the default one (socratic).
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let calls = env.f.llm.requests.lock().unwrap();
    let context = &calls[1].system[1].text;
    assert!(!context.contains("Skill attive"), "{context}");
    assert!(!context.contains("Modalità di tutoraggio"), "{context}");
    // No section, no rules.
    assert!(!context.contains("## Regole"), "{context}");
    // The plan section runs straight into the next heading, as before.
    assert!(
        context.contains("\n\n## Che cosa la persona ha già dimostrato"),
        "{context}"
    );
    assert!(!context.contains("{{"));
}

#[tokio::test]
async fn the_generator_sees_the_skills_and_the_concept_keys_but_no_socratic_section_by_default() {
    let plan = with_skill_keys(plan_json(), &["stop", "stop", "tempo", "diaframma"]);
    let env = LessonEnv::new(vec![
        say(&plan.to_string()),
        say(&skilled_doc("stop").to_string()),
    ])
    .await
    .with_skills(&skill_tree())
    .await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let calls = env.f.llm.requests.lock().unwrap();
    let context = &calls[1].system[1].text;
    assert!(
        context.contains("\n\n## Skill attive dell'argomento\n- [stop] Abilità stop (branch: main)\n- [tempo] Abilità tempo (branch: main)\n"),
        "{context}"
    );
    assert!(context.contains("   Skill: tempo\n"), "{context}");
    assert_eq!(
        context.matches("## Regole per il campo «skill»").count(),
        1,
        "{context}"
    );
    assert!(!context.contains("## Regole della modalità socratica"));
    assert!(!context.contains("Modalità di tutoraggio"), "{context}");
}

#[tokio::test]
async fn the_socratic_mode_and_surprise_check_reach_the_generator_when_given() {
    let mut env = LessonEnv::new(vec![
        say(&plan_json().to_string()),
        say(&socratic_doc(None).to_string()),
    ])
    .await;
    env.socratic = Some(crate::SocraticInput {
        mode: domain::TopicMode::Socratic,
        surprise: Some(crate::SurpriseCheck {
            skill_key: domain::SkillKey::parse("iso").unwrap(),
            skill_name: "Abilità iso".into(),
            probe: domain::Probe::TeachBack,
        }),
    });
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let calls = env.f.llm.requests.lock().unwrap();
    let context = &calls[1].system[1].text;
    assert!(
        context.contains("\n\n## Modalità di tutoraggio\nModalità: socratic\nControllo a sorpresa: skill [iso] Abilità iso, probe: teach_back\n\n## Regole della modalità socratica"),
        "{context}"
    );
    assert_eq!(
        context
            .matches("## Regole della modalità socratica")
            .count(),
        1,
        "{context}"
    );
    // No skills in this topic: no skill rules. The repair call reuses this
    // system context, so the rules reach it without a change of its own.
    assert!(!context.contains("## Regole per il campo «skill»"));
}

// ------------------------------------------------- lesson kind (#23)

#[tokio::test]
async fn a_diagnostic_kind_reaches_the_generator_and_the_validator_enforces_it() {
    let plan = with_skill_keys(plan_json(), &["stop", "stop", "tempo", "diaframma"]);
    let mut env = LessonEnv::new(vec![
        say(&plan.to_string()),
        // A normal lesson: its exercises are not diagnostic open answers.
        say(&lesson_doc().to_string()),
        say(&lesson_doc().to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await
    .with_skills(&skill_tree())
    .await;
    env.lesson_kind = Some(crate::LessonKindInput::Diagnostic {
        branch: domain::SkillKey::parse("main").unwrap(),
    });
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(job.error.unwrap().code, JobErrorCode::InvalidOutput);
    assert_eq!(env.lesson_rows(), 0);
    let calls = env.f.llm.requests.lock().unwrap();
    assert_eq!(calls.len(), 4, "planner + the document and two repairs");
    let context = &calls[1].system[1].text;
    assert!(
        context.contains(
            "\n\n## Tipo di lezione\nTipo: diagnostic\nRamo: [main] Fotografia\nSkill del ramo, in ordine:\n- [stop] Abilità stop: Sa fare la cosa. (domande: 2)\n"
        ),
        "{context}"
    );
    // The kind section replaces the skills one.
    assert!(
        !context.contains("Skill attive dell'argomento"),
        "{context}"
    );
    assert!(
        !context.contains("## Regole per il campo «skill»"),
        "{context}"
    );
    assert_eq!(calls[2].trace_label, "generator.repair");
    assert!(
        format!("{:?}", calls[2].messages).contains("socratic_structure"),
        "{:?}",
        calls[2].messages
    );
}

#[tokio::test]
async fn a_kind_naming_a_branch_the_topic_lacks_is_an_internal_error() {
    let plan = with_skill_keys(plan_json(), &["stop", "stop", "tempo", "diaframma"]);
    let mut env = LessonEnv::new(vec![say(&plan.to_string())])
        .await
        .with_skills(&skill_tree())
        .await;
    env.lesson_kind = Some(crate::LessonKindInput::BranchAssessment {
        branch: domain::SkillKey::parse("nope").unwrap(),
    });
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(job.error.unwrap().code, JobErrorCode::Internal);
    assert_eq!(env.calls(), 1, "the Generator is never called");
}
