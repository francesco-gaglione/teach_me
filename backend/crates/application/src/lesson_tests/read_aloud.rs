use super::*;

// ----------------------------------------------------------- read aloud

fn readable_count(document: &Value) -> usize {
    domain::readable_blocks(document).len()
}

async fn queued_blocks(env: &LessonEnv, lesson: LessonId) -> usize {
    let a = env.audio.as_ref().unwrap();
    let voice = a.preparer.voice_of(domain::UserId::OWNER).await.unwrap();
    a.preparer.states(lesson, &voice).await.unwrap().len()
}

#[tokio::test]
async fn a_generated_lesson_has_its_audio_queued_and_made_in_the_background() {
    let env = LessonEnv::new(vec![
        say(&plan_json().to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await
    .with_audio();
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let Some(JobResult::LessonGeneration { lesson_id, .. }) = job.result else {
        panic!("no result");
    };
    let readable = readable_count(&lesson_doc());
    assert!(readable > 0);
    assert_eq!(queued_blocks(&env, lesson_id).await, readable);

    let a = env.audio.as_ref().unwrap();
    for _ in 0..readable {
        assert_eq!(
            a.worker.step().await.unwrap(),
            crate::audio_queue::Step::Made
        );
    }
    assert_eq!(
        a.worker.step().await.unwrap(),
        crate::audio_queue::Step::Idle
    );
    assert_eq!(queued_blocks(&env, lesson_id).await, 0);
}

#[tokio::test]
async fn lessons_generate_and_open_with_read_aloud_off() {
    let env = LessonEnv::new(vec![
        say(&plan_json().to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await;
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let lesson = env.store_lesson(lesson_doc()).await;
    env.lessons()
        .view(domain::UserId::OWNER, lesson.id)
        .await
        .unwrap();
}

#[tokio::test]
async fn opening_a_lesson_queues_its_missing_audio_and_requeues_failed_blocks() {
    let env = LessonEnv::new(vec![]).await.with_audio();
    let lesson = env.store_lesson(lesson_doc()).await;
    let readable = readable_count(&lesson_doc());
    assert_eq!(queued_blocks(&env, lesson.id).await, 0);

    env.lessons()
        .view(domain::UserId::OWNER, lesson.id)
        .await
        .unwrap();
    assert_eq!(queued_blocks(&env, lesson.id).await, readable);

    // Every block fails three times.
    let a = env.audio.as_ref().unwrap();
    *a.tts.fail.lock().unwrap() = crate::audio::tests::FailMode::Rejects;
    for _ in 0..3 * readable {
        a.worker.step().await.unwrap();
    }
    let voice = a.preparer.voice_of(domain::UserId::OWNER).await.unwrap();
    let states = a.preparer.states(lesson.id, &voice).await.unwrap();
    assert!(
        states
            .values()
            .all(|s| *s == domain::BlockAudioState::Failed)
    );

    // Reopened: all queued again.
    env.lessons()
        .view(domain::UserId::OWNER, lesson.id)
        .await
        .unwrap();
    let states = a.preparer.states(lesson.id, &voice).await.unwrap();
    assert_eq!(states.len(), readable);
    assert!(
        states
            .values()
            .all(|s| *s == domain::BlockAudioState::Queued)
    );
}

#[tokio::test]
async fn opening_a_lesson_moves_it_ahead_of_the_others() {
    let env = LessonEnv::new(vec![]).await.with_audio();
    let first = env.store_lesson(lesson_doc()).await;
    let second = env.store_lesson(lesson_doc()).await;
    let a = env.audio.as_ref().unwrap();
    let doc = lesson_doc();
    let owner = domain::UserId::OWNER;
    a.preparer
        .prepare(owner, first.id, &doc, domain::ContentLanguage::It, false)
        .await
        .unwrap();
    a.preparer
        .prepare(owner, second.id, &doc, domain::ContentLanguage::It, false)
        .await
        .unwrap();

    env.lessons().view(owner, second.id).await.unwrap();
    let next = domain::AudioQueue::claim_next(a.queue.as_ref())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(next.request.lesson_id, second.id);
}

#[tokio::test]
async fn a_failed_external_block_plays_its_local_clip_through_the_manifest() {
    use crate::{ManifestStatus, audio::tests::FailMode};
    let owner = domain::UserId::OWNER;
    let env = LessonEnv::new(vec![]).await.with_external_audio(1000, true);
    let lesson = env.store_lesson(lesson_doc()).await;
    let a = env.audio.as_ref().unwrap();
    *a.ext.as_ref().unwrap().fail.lock().unwrap() = FailMode::Unavailable;
    env.lessons().view(owner, lesson.id).await.unwrap();
    // Opening queues nothing for an external voice: the user asks for the blocks.
    let all: Vec<String> = domain::readable_blocks(&lesson_doc())
        .into_iter()
        .map(|b| b.block_id)
        .collect();
    a.preparer
        .request(
            owner,
            lesson.id,
            &lesson_doc(),
            domain::ContentLanguage::It,
            &all,
        )
        .await
        .unwrap();
    let service = crate::AudioService::new(
        Some(a.preparer.clone()),
        env.f.repo.clone(),
        env.f.repo.clone(),
        a.users.clone(),
    );
    let first = domain::readable_blocks(&lesson_doc())[0].block_id.clone();

    // The default voice is the external one: everything is pending, no clip.
    let manifest = service.manifest(owner, lesson.id).await.unwrap();
    assert_eq!(manifest.voice.as_deref(), Some("x1"));
    assert!(
        manifest
            .blocks
            .iter()
            .all(|b| b.status == ManifestStatus::Pending && b.clip.is_none())
    );

    // The first block fails at once and is made by the local engine.
    assert_eq!(
        a.worker.step().await.unwrap(),
        crate::audio_queue::Step::Failed(domain::BlockAudioState::Failed)
    );
    assert_eq!(
        a.worker.step().await.unwrap(),
        crate::audio_queue::Step::Made
    );
    let manifest = service.manifest(owner, lesson.id).await.unwrap();
    let block = manifest
        .blocks
        .iter()
        .find(|b| b.block_id == first)
        .unwrap();
    assert_eq!(block.status, ManifestStatus::Failed);
    let clip = block.clip.as_ref().expect("the local clip stands in");
    assert_eq!(clip.voice, "a");
    // The user may read it: the manifest granted it.
    assert!(service.clip(owner, clip.id).await.is_ok());
}

#[tokio::test]
async fn a_block_failed_at_once_stays_pending_until_its_local_clip_exists() {
    use crate::ManifestStatus;
    let owner = domain::UserId::OWNER;
    // A cap of 0 characters: every external call is refused.
    let env = LessonEnv::new(vec![]).await.with_external_audio(0, true);
    let lesson = env.store_lesson(lesson_doc()).await;
    let a = env.audio.as_ref().unwrap();
    env.lessons().view(owner, lesson.id).await.unwrap();
    // Opening queues nothing for an external voice: the user asks for the blocks.
    let all: Vec<String> = domain::readable_blocks(&lesson_doc())
        .into_iter()
        .map(|b| b.block_id)
        .collect();
    a.preparer
        .request(
            owner,
            lesson.id,
            &lesson_doc(),
            domain::ContentLanguage::It,
            &all,
        )
        .await
        .unwrap();
    let service = crate::AudioService::new(
        Some(a.preparer.clone()),
        env.f.repo.clone(),
        env.f.repo.clone(),
        a.users.clone(),
    );
    let first = domain::readable_blocks(&lesson_doc())[0].block_id.clone();
    let status_of = |m: &crate::Manifest| {
        let b = m.blocks.iter().find(|b| b.block_id == first).unwrap();
        (b.status, b.clip.is_some())
    };

    // The external entry fails, the local one is queued ahead of the line.
    assert_eq!(
        a.worker.step().await.unwrap(),
        crate::audio_queue::Step::Failed(domain::BlockAudioState::Failed)
    );
    let manifest = service.manifest(owner, lesson.id).await.unwrap();
    assert_eq!(status_of(&manifest), (ManifestStatus::Pending, false));

    // The local clip is made: it stands in, the block is failed for good.
    assert_eq!(
        a.worker.step().await.unwrap(),
        crate::audio_queue::Step::Made
    );
    let manifest = service.manifest(owner, lesson.id).await.unwrap();
    assert_eq!(status_of(&manifest), (ManifestStatus::Failed, true));
    let clip = manifest
        .blocks
        .iter()
        .find(|b| b.block_id == first)
        .unwrap();
    assert_eq!(clip.clip.as_ref().unwrap().voice, "a");
}

#[tokio::test]
async fn the_voice_list_tags_each_voice_with_its_engine() {
    let env = LessonEnv::new(vec![]).await.with_external_audio(1000, true);
    let a = env.audio.as_ref().unwrap();
    let service = crate::AudioService::new(
        Some(a.preparer.clone()),
        env.f.repo.clone(),
        env.f.repo.clone(),
        a.users.clone(),
    );
    let list = service.voices().await.unwrap();
    assert_eq!(list.default_voice.as_deref(), Some("x1"));
    assert_eq!(
        list.engines
            .iter()
            .map(|e| (e.id, e.external, e.default_voice.as_str()))
            .collect::<Vec<_>>(),
        [("local", false, "a"), ("elevenlabs", true, "x1")]
    );
    assert_eq!(
        list.voices
            .iter()
            .map(|v| (v.voice.id.as_str(), v.engine))
            .collect::<Vec<_>>(),
        [
            ("a", "local"),
            ("b", "local"),
            ("x1", "elevenlabs"),
            ("x2", "elevenlabs")
        ]
    );
    // Choosing an external voice is allowed like any listed voice.
    let user = service
        .set_voice(domain::UserId::OWNER, "x2")
        .await
        .unwrap();
    assert_eq!(user.tts_voice.as_deref(), Some("x2"));
}

#[tokio::test]
async fn the_external_list_can_change_while_the_service_runs() {
    let env = LessonEnv::new(vec![]).await.with_external_audio(1000, true);
    let a = env.audio.as_ref().unwrap();
    let service = crate::AudioService::new(
        Some(a.preparer.clone()),
        env.f.repo.clone(),
        env.f.repo.clone(),
        a.users.clone(),
    );
    let owner = domain::UserId::OWNER;
    service.set_voice(owner, "x2").await.unwrap();

    // The engine's list comes back empty: it disappears, the saved voice is
    // unlisted (the default stands in) and cannot be chosen again.
    a.preparer.set_external_voices(vec![]).await.unwrap();
    let list = service.voices().await.unwrap();
    assert_eq!(list.default_voice.as_deref(), Some("a"));
    assert_eq!(list.engines.len(), 1);
    assert_eq!(list.voices.len(), 2);
    let user = domain::UserRepository::get(&*a.users, owner)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(a.preparer.effective_voice(user.tts_voice.as_deref()), "a");
    let err = service.set_voice(owner, "x2").await.unwrap_err();
    assert!(matches!(err, crate::AppError::Validation(_)), "{err:?}");

    // A new list: the voices are valid again.
    a.preparer
        .set_external_voices(vec![domain::Voice {
            id: "x2".into(),
            label: "X2".into(),
        }])
        .await
        .unwrap();
    assert_eq!(a.preparer.effective_voice(Some("x2")), "x2");
    service.set_voice(owner, "x2").await.unwrap();
}

struct BrokenQueue;

#[async_trait::async_trait]
impl domain::AudioQueue for BrokenQueue {
    async fn enqueue(
        &self,
        _: LessonId,
        _: &str,
        _: &[domain::AudioRequest],
        _: bool,
    ) -> Result<(), domain::RepositoryError> {
        Err(domain::RepositoryError::Storage("down".into()))
    }
    async fn enqueue_fallback(
        &self,
        _: LessonId,
        _: &str,
        _: &[domain::AudioRequest],
    ) -> Result<(), domain::RepositoryError> {
        Err(domain::RepositoryError::Storage("down".into()))
    }
    async fn claim_next(&self) -> Result<Option<domain::QueuedAudio>, domain::RepositoryError> {
        Ok(None)
    }
    async fn complete(&self, _: i64) -> Result<(), domain::RepositoryError> {
        Ok(())
    }
    async fn release(&self, _: i64) -> Result<(), domain::RepositoryError> {
        Ok(())
    }
    async fn record_failure(
        &self,
        _: i64,
        _: u32,
    ) -> Result<domain::BlockAudioState, domain::RepositoryError> {
        Ok(domain::BlockAudioState::Failed)
    }
    async fn recover(&self) -> Result<u64, domain::RepositoryError> {
        Ok(0)
    }
    async fn states(
        &self,
        _: LessonId,
        _: &str,
    ) -> Result<std::collections::HashMap<String, domain::BlockAudioState>, domain::RepositoryError>
    {
        Ok(std::collections::HashMap::new())
    }
}

#[tokio::test]
async fn a_queue_that_fails_never_fails_the_opening_or_the_generation() {
    let mut env = LessonEnv::new(vec![
        say(&plan_json().to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await
    .with_audio();
    // The same worker env, but its queue refuses every write.
    let a = env.audio.take().unwrap();
    let (preparer, worker) = crate::AudioPreparer::new(
        a.cache.clone(),
        Arc::new(BrokenQueue),
        crate::fakes::MemUsers::with_owner(),
        crate::AudioSettings::default(),
    );
    env.audio = Some(crate::audio_queue::tests::Env {
        preparer,
        worker,
        ..a
    });

    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let lesson = env.store_lesson(lesson_doc()).await;
    let view = env
        .lessons()
        .view(domain::UserId::OWNER, lesson.id)
        .await
        .unwrap();
    assert_eq!(view.lesson.id, lesson.id);
}

fn external_service(env: &LessonEnv) -> crate::AudioService {
    let a = env.audio.as_ref().unwrap();
    crate::AudioService::new(
        Some(a.preparer.clone()),
        env.f.repo.clone(),
        env.f.repo.clone(),
        a.users.clone(),
    )
}

fn readable_ids() -> Vec<String> {
    domain::readable_blocks(&lesson_doc())
        .into_iter()
        .map(|b| b.block_id)
        .collect()
}

fn status_map(m: &crate::Manifest) -> Vec<(String, crate::ManifestStatus)> {
    m.blocks
        .iter()
        .map(|b| (b.block_id.clone(), b.status))
        .collect()
}

#[tokio::test]
async fn a_generated_lesson_queues_nothing_for_an_external_voice() {
    let env = LessonEnv::new(vec![
        say(&plan_json().to_string()),
        say(&lesson_doc().to_string()),
    ])
    .await
    .with_external_audio(1000, true);
    let job = env.generate().await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let Some(JobResult::LessonGeneration { lesson_id, .. }) = job.result else {
        panic!("no result");
    };
    assert_eq!(queued_blocks(&env, lesson_id).await, 0);
}

#[tokio::test]
async fn an_external_voice_shows_on_request_until_the_user_asks_and_then_pending() {
    use crate::ManifestStatus::{OnRequest, Pending};
    let owner = domain::UserId::OWNER;
    let env = LessonEnv::new(vec![]).await.with_external_audio(1000, true);
    let lesson = env.store_lesson(lesson_doc()).await;
    let service = external_service(&env);
    let ids = readable_ids();
    assert!(ids.len() >= 4, "the fixture needs four readable blocks");

    // Opening queues nothing and the manifest asks for nothing.
    env.lessons().view(owner, lesson.id).await.unwrap();
    assert_eq!(queued_blocks(&env, lesson.id).await, 0);
    let manifest = service.manifest(owner, lesson.id).await.unwrap();
    assert_eq!(manifest.voice.as_deref(), Some("x1"));
    assert!(
        manifest
            .blocks
            .iter()
            .all(|b| b.status == OnRequest && b.clip.is_none())
    );

    // Duplicates collapse before the count: two distinct ids out of four.
    let asked = [
        ids[1].clone(),
        ids[1].clone(),
        ids[0].clone(),
        ids[0].clone(),
    ];
    let manifest = service
        .request_audio(owner, lesson.id, &asked)
        .await
        .unwrap();
    let status = status_map(&manifest);
    for (id, s) in &status {
        let expected = if *id == ids[0] || *id == ids[1] {
            Pending
        } else {
            OnRequest
        };
        assert_eq!(*s, expected, "{id}");
    }
    assert_eq!(queued_blocks(&env, lesson.id).await, 2);
}

#[tokio::test]
async fn an_on_request_block_may_carry_the_clip_of_another_voice() {
    use crate::ManifestStatus::OnRequest;
    let owner = domain::UserId::OWNER;
    let env = LessonEnv::new(vec![]).await.with_external_audio(1000, true);
    let lesson = env.store_lesson(lesson_doc()).await;
    let a = env.audio.as_ref().unwrap();
    let first = domain::readable_blocks(&lesson_doc()).remove(0);
    a.preparer
        .cache()
        .ensure(&first.text, "a", domain::ContentLanguage::It)
        .await
        .unwrap();

    let manifest = external_service(&env)
        .manifest(owner, lesson.id)
        .await
        .unwrap();
    let block = manifest
        .blocks
        .iter()
        .find(|b| b.block_id == first.block_id)
        .unwrap();
    assert_eq!(block.status, OnRequest);
    assert_eq!(block.clip.as_ref().map(|c| c.voice.as_str()), Some("a"));
}

#[tokio::test]
async fn an_audio_request_is_checked_in_order_and_each_error_has_its_issue() {
    use domain::IssueKind::{Invalid, TooLong, TooShort};
    let owner = domain::UserId::OWNER;
    let env = LessonEnv::new(vec![]).await.with_external_audio(1000, true);
    let lesson = env.store_lesson(lesson_doc()).await;
    let service = external_service(&env);
    let ids = readable_ids();
    let issue = |e: AppError| match e {
        AppError::Validation(v) => v
            .into_iter()
            .map(|i| (i.field, i.issue))
            .collect::<Vec<_>>(),
        other => panic!("not a validation error: {other:?}"),
    };

    let e = service
        .request_audio(owner, lesson.id, &[])
        .await
        .unwrap_err();
    assert_eq!(issue(e), [("block_ids", TooShort)]);
    let e = service
        .request_audio(owner, lesson.id, &ids[..4])
        .await
        .unwrap_err();
    assert_eq!(issue(e), [("block_ids", TooLong)]);
    let e = service
        .request_audio(owner, lesson.id, &[ids[0].clone(), "nope".into()])
        .await
        .unwrap_err();
    assert_eq!(issue(e), [("block_ids", Invalid)]);
    // Nothing was queued by any of the refused requests.
    assert_eq!(queued_blocks(&env, lesson.id).await, 0);

    // The lesson comes first: someone else's lesson is 404 even with a bad body.
    let stranger = domain::LessonId::new(Uuid::from_u128(0xdead));
    let e = service
        .request_audio(owner, stranger, &[])
        .await
        .unwrap_err();
    assert!(matches!(e, AppError::NotFound));
}

#[tokio::test]
async fn an_audio_request_with_read_aloud_off_is_a_conflict_after_the_lesson_check() {
    let owner = domain::UserId::OWNER;
    let env = LessonEnv::new(vec![]).await;
    let lesson = env.store_lesson(lesson_doc()).await;
    let service = crate::AudioService::new(
        None,
        env.f.repo.clone(),
        env.f.repo.clone(),
        crate::fakes::MemUsers::with_owner(),
    );
    let e = service
        .request_audio(owner, lesson.id, &[])
        .await
        .unwrap_err();
    assert!(matches!(
        e,
        AppError::Conflict(crate::ConflictReason::ReadAloudOff)
    ));
    let stranger = domain::LessonId::new(Uuid::from_u128(0xdead));
    let e = service
        .request_audio(owner, stranger, &[])
        .await
        .unwrap_err();
    assert!(matches!(e, AppError::NotFound));
}
