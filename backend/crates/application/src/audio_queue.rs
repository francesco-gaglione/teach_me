//! Preparing the audio of lessons in the background (ADR 0013 §5, §11,
//! `docs/contracts/audio.md` §1).
//!
//! [`AudioPreparer`] puts the blocks that have no clip on the persistent queue;
//! [`AudioWorker`] is the single worker that makes them, one at a time. The
//! queue is internal: it is not a `Job` and never uses the LLM key.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use domain::{
    AudioQueue, AudioRequest, BlockAudioState, ContentLanguage, LessonId, RepositoryError,
    SpeechError, UserId, UserRepository, readable_blocks,
};
use serde_json::Value;
use tokio::sync::Notify;

use crate::audio::{AudioError, ClipCache, SAMPLE_LANGUAGE, SAMPLE_TEXT};

#[derive(Debug, Clone, Copy)]
pub struct AudioSettings {
    /// Failed tries after which a block is `failed` (ADR 0013 §11).
    pub max_attempts: u32,
    /// How long the worker waits when the engine is down before it tries again.
    pub unavailable_backoff: Duration,
    /// How long it sleeps with an empty queue if nobody wakes it.
    pub idle_poll: Duration,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            unavailable_backoff: Duration::from_secs(60),
            idle_poll: Duration::from_mins(5),
        }
    }
}

/// A voice sample still to make. Samples are not in the persistent queue: they
/// are cheap to work out again at every start, and the worker only takes one
/// when no lesson is waiting.
#[derive(Debug)]
struct SampleTask {
    voice: String,
    attempts: u32,
}

type Samples = Arc<Mutex<VecDeque<SampleTask>>>;

/// The side that asks for audio: lesson generation and the opening of a lesson.
pub struct AudioPreparer {
    cache: Arc<ClipCache>,
    queue: Arc<dyn AudioQueue>,
    users: Arc<dyn UserRepository>,
    wake: Arc<Notify>,
    samples: Samples,
}

impl AudioPreparer {
    /// The preparer and the worker that serves it share the queue and the
    /// wake-up signal.
    #[must_use]
    pub fn new(
        cache: Arc<ClipCache>,
        queue: Arc<dyn AudioQueue>,
        users: Arc<dyn UserRepository>,
        settings: AudioSettings,
    ) -> (Arc<Self>, Arc<AudioWorker>) {
        let wake = Arc::new(Notify::new());
        let samples = Samples::default();
        let worker = Arc::new(AudioWorker {
            cache: cache.clone(),
            queue: queue.clone(),
            wake: wake.clone(),
            samples: samples.clone(),
            settings,
        });
        (
            Arc::new(Self {
                cache,
                queue,
                users,
                wake,
                samples,
            }),
            worker,
        )
    }

    #[must_use]
    pub fn cache(&self) -> &Arc<ClipCache> {
        &self.cache
    }

    /// The voice a saved choice stands for: itself while the server still
    /// lists it, else the default (`audio.md` §4.2).
    #[must_use]
    pub fn effective_voice(&self, saved: Option<&str>) -> String {
        saved
            .and_then(|s| self.cache.voices().into_iter().find(|v| v.id == s))
            .map_or_else(|| self.cache.default_voice(), |v| v.id)
    }

    /// The voice `user` listens with.
    pub async fn voice_of(&self, user: UserId) -> Result<String, AudioError> {
        let user = self
            .users
            .get(user)
            .await?
            .ok_or(AudioError::Repository(RepositoryError::NotFound))?;
        Ok(self.effective_voice(user.tts_voice.as_deref()))
    }

    /// Replaces the voices of the external engine (a refreshed list) and
    /// queues the samples of the new ones. The entry point of the refresh
    /// loop; an empty list switches the engine off.
    pub async fn set_external_voices(&self, voices: Vec<domain::Voice>) -> Result<(), AudioError> {
        self.cache.set_external_voices(voices);
        self.prepare_samples().await
    }

    /// Queues the sample of every listed voice that has none, to be made
    /// after all the lesson work. Run at startup; asking twice is harmless.
    pub async fn prepare_samples(&self) -> Result<(), AudioError> {
        for voice in self.cache.voices() {
            if self
                .cache
                .find(SAMPLE_TEXT, &voice.id, SAMPLE_LANGUAGE)
                .await?
                .is_some()
            {
                continue;
            }
            let mut tasks = self
                .samples
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !tasks.iter().any(|t| t.voice == voice.id) {
                tasks.push_back(SampleTask {
                    voice: voice.id.clone(),
                    attempts: 0,
                });
            }
        }
        self.wake.notify_one();
        Ok(())
    }

    /// Queues the readable blocks of `document` that have no clip in the
    /// user's voice. With `front` (a lesson opened by the user) its queued
    /// blocks also move ahead of every other lesson's, and blocks that had
    /// `failed` are queued again.
    ///
    /// With an external voice nothing is queued, so the monthly characters
    /// are spent only on what the user asks to hear ([`Self::request`], ADR
    /// 0025 update 2026-12-08); the clips found are still granted.
    pub async fn prepare(
        &self,
        user: UserId,
        lesson: LessonId,
        document: &Value,
        language: ContentLanguage,
        front: bool,
    ) -> Result<(), AudioError> {
        let voice = self.voice_of(user).await?;
        let missing = self
            .scan(user, lesson, document, language, &voice, None)
            .await?;
        if self.cache.is_external_voice(&voice) {
            return Ok(());
        }
        if missing.is_empty() && !front {
            return Ok(());
        }
        self.queue.enqueue(lesson, &voice, &missing, front).await?;
        if !missing.is_empty() {
            self.wake.notify_one();
        }
        Ok(())
    }

    /// The audio the user asks for (`audio.md` §3.1): every distinct block of
    /// `block_ids` that has no clip in the user's voice is queued ahead of
    /// all other entries, and one that had `failed` starts over. It works for
    /// local voices too, where it only moves the blocks to the front. Ids that
    /// are not readable blocks of `document` are ignored: the caller checks
    /// them.
    pub async fn request(
        &self,
        user: UserId,
        lesson: LessonId,
        document: &Value,
        language: ContentLanguage,
        block_ids: &[String],
    ) -> Result<(), AudioError> {
        let voice = self.voice_of(user).await?;
        let wanted: HashSet<&str> = block_ids.iter().map(String::as_str).collect();
        let missing = self
            .scan(user, lesson, document, language, &voice, Some(&wanted))
            .await?;
        if missing.is_empty() {
            return Ok(());
        }
        // `enqueue_fallback` and not `enqueue`: the entries of the lesson's
        // other voices are not obsolete here (the local fallback of a block
        // that failed in the external voice may still be waiting).
        self.queue
            .enqueue_fallback(lesson, &voice, &missing)
            .await?;
        self.wake.notify_one();
        Ok(())
    }

    /// Finds the clips of the readable blocks (only `wanted`, if given) in
    /// `voice`, grants them to `user` and returns the requests of the blocks
    /// that have none.
    async fn scan(
        &self,
        user: UserId,
        lesson: LessonId,
        document: &Value,
        language: ContentLanguage,
        voice: &str,
        wanted: Option<&HashSet<&str>>,
    ) -> Result<Vec<AudioRequest>, AudioError> {
        let mut missing = Vec::new();
        let mut found = Vec::new();
        // Opening a lesson is a use of its clips: a clip found here is not
        // queued again, so it must not be deleted before the manifest that
        // follows names it (`ClipCache::clean_up`).
        let held = self.cache.hold().await;
        for block in readable_blocks(document) {
            if wanted.is_some_and(|w| !w.contains(block.block_id.as_str())) {
                continue;
            }
            if let Some(clip) = self.cache.find(&block.text, voice, language).await? {
                found.push(clip.id);
            } else {
                missing.push(AudioRequest {
                    lesson_id: lesson,
                    voice: voice.to_owned(),
                    language,
                    block_id: block.block_id,
                    text: block.text,
                });
            }
        }
        self.cache.grant(user, &found).await?;
        drop(held);
        Ok(missing)
    }

    /// Which blocks of the lesson are waiting, being made or out of attempts
    /// for `voice`. A block that is not in the map has its clip or was never
    /// requested: the manifest tells them apart by looking for the clip.
    pub async fn states(
        &self,
        lesson: LessonId,
        voice: &str,
    ) -> Result<HashMap<String, BlockAudioState>, AudioError> {
        Ok(self.queue.states(lesson, voice).await?)
    }
}

/// What one turn of the worker did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Nothing queued.
    Idle,
    /// The clip was made.
    Made,
    /// The clip was already there: nothing to make.
    Cached,
    /// The attempt failed; the block is in this state now.
    Failed(BlockAudioState),
    /// The engine (or the metadata store) could not be reached: the block is
    /// back in the queue with no attempt used and the worker should back off.
    Unavailable,
}

/// Makes the queued clips, one at a time, in queue order.
pub struct AudioWorker {
    cache: Arc<ClipCache>,
    queue: Arc<dyn AudioQueue>,
    wake: Arc<Notify>,
    samples: Samples,
    settings: AudioSettings,
}

impl AudioWorker {
    /// Entries that were running when the process stopped are queued again.
    pub async fn recover(&self) -> Result<u64, AudioError> {
        Ok(self.queue.recover().await?)
    }

    /// Takes the next entry and makes its clip.
    pub async fn step(&self) -> Result<Step, AudioError> {
        let Some(next) = self.queue.claim_next().await? else {
            return self.sample_step().await;
        };
        let AudioRequest {
            lesson_id,
            voice,
            language,
            block_id,
            text,
        } = &next.request;
        // The external voice left the list (a refresh) after the block was
        // queued: the local engine does not know it, so the block is spoken in
        // the local default voice, with no attempt spent (ADR 0025 §4).
        if self.cache.is_unlisted_voice(voice) {
            if self.cache.awaiting_first_external_list() {
                // After a restart the list is not fetched yet: the voice may
                // well be listed soon, so the block waits (same back-off as an
                // engine that is down) instead of changing voice mid-lesson.
                // Only for the grace period: a bad key must not stall the
                // worker for good.
                tracing::warn!("external voice list not loaded yet: audio worker backs off");
                self.queue.release(next.entry).await?;
                return Ok(Step::Unavailable);
            }
            return self.reroute(next.entry, &next.request).await;
        }
        // A clip made meanwhile (another lesson shares the text, or the entry
        // was queued twice around a restart) needs no engine.
        match self.cache.find(text, voice, *language).await {
            Ok(Some(_)) => {
                self.queue.complete(next.entry).await?;
                return Ok(Step::Cached);
            }
            Ok(None) => {}
            Err(e) => return self.give_back(next.entry, &e).await,
        }
        match self.cache.ensure(text, voice, *language).await {
            Ok(_) => {
                self.queue.complete(next.entry).await?;
                Ok(Step::Made)
            }
            Err(e) => {
                let external = self.cache.is_external_voice(voice);
                let not_allowed =
                    external && matches!(e, AudioError::Speech(SpeechError::VoiceNotAllowed(_)));
                if not_allowed {
                    // The plan refuses this voice: it leaves the list until
                    // the next refresh; the block falls back below.
                    self.cache.remove_external_voice(voice);
                }
                // A refresh dropped the voice between the check above and the
                // engine's own lookup.
                if matches!(e, AudioError::Speech(SpeechError::UnknownVoice))
                    && (external || self.cache.is_unlisted_voice(voice))
                {
                    return self.reroute(next.entry, &next.request).await;
                }
                // Our own storage failing is never the engine's fault.
                if matches!(e, AudioError::Repository(_)) {
                    return self.give_back(next.entry, &e).await;
                }
                if matches!(e, AudioError::Speech(SpeechError::Unavailable(_))) && !external {
                    return self.give_back(next.entry, &e).await;
                }
                // An external engine that is down or capped does not get a
                // back-off loop: the entry fails at once and the local engine
                // takes the block (ADR 0025 §4).
                let at_once = external
                    && matches!(
                        e,
                        AudioError::CapReached
                            | AudioError::Speech(
                                SpeechError::Unavailable(_) | SpeechError::VoiceNotAllowed(_)
                            )
                    );
                let max_attempts = if at_once {
                    1
                } else {
                    self.settings.max_attempts
                };
                let state = self.queue.record_failure(next.entry, max_attempts).await?;
                tracing::warn!(
                    lesson = %lesson_id, block = %block_id, voice = %voice, error = %e.log_kind(),
                    state = ?state, "audio of a block failed"
                );
                if external
                    && state == BlockAudioState::Failed
                    && let Err(e) = self.fall_back(&next.request).await
                {
                    tracing::warn!(error = %e.log_kind(), "could not queue the local fallback of a block");
                }
                Ok(Step::Failed(state))
            }
        }
    }

    /// Drops the entry of a voice that is gone and queues the block in the
    /// local default voice. No attempt is recorded and no entry is left
    /// `failed` under the dead voice.
    async fn reroute(&self, entry: i64, request: &AudioRequest) -> Result<Step, AudioError> {
        tracing::warn!(
            lesson = %request.lesson_id, block = %request.block_id, voice = %request.voice,
            "external voice no longer listed: the block goes to the local voice"
        );
        // The local block is queued before the old entry goes: if queueing
        // fails the entry is given back (no attempt) and nothing is lost. The
        // unique key (lesson, voice, block) makes a repeat harmless.
        if let Err(e) = self.fall_back(request).await {
            return self.give_back(entry, &e).await;
        }
        self.queue.complete(entry).await?;
        Ok(Step::Cached)
    }

    /// Queues `request` in the local engine's default voice, ahead of the
    /// line, unless that clip already exists. On error nothing was queued: the
    /// reroute path gives its entry back; after a real failure of an
    /// unavailable engine the external entry is already `failed` and the error
    /// is only logged (opening the lesson again starts over).
    async fn fall_back(&self, request: &AudioRequest) -> Result<(), AudioError> {
        let voice = self.cache.local_default_voice();
        if self
            .cache
            .find(&request.text, &voice, request.language)
            .await?
            .is_some()
        {
            return Ok(());
        }
        let local = AudioRequest {
            voice: voice.clone(),
            ..request.clone()
        };
        self.queue
            .enqueue_fallback(request.lesson_id, &voice, &[local])
            .await?;
        Ok(())
    }

    /// With no lesson waiting, makes one voice sample if any is missing.
    async fn sample_step(&self) -> Result<Step, AudioError> {
        let task = self
            .samples
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pop_front();
        let Some(mut task) = task else {
            return Ok(Step::Idle);
        };
        // The voice left the list since it was queued: nothing to make.
        if self.cache.engine_of(&task.voice).is_none() {
            return Ok(Step::Cached);
        }
        match self
            .cache
            .find(SAMPLE_TEXT, &task.voice, SAMPLE_LANGUAGE)
            .await
        {
            Ok(Some(_)) => return Ok(Step::Cached),
            Ok(None) => {}
            Err(e) => return Ok(self.sample_back(task, &e, false)),
        }
        let external = self.cache.is_external_voice(&task.voice);
        match self
            .cache
            .ensure(SAMPLE_TEXT, &task.voice, SAMPLE_LANGUAGE)
            .await
        {
            Ok(_) => Ok(Step::Made),
            // An external sample that cannot be made is dropped, with no
            // back-off loop (the next start tries again); no fallback: a
            // sample is about that one voice.
            Err(
                e @ (AudioError::CapReached
                | AudioError::Speech(
                    SpeechError::Unavailable(_) | SpeechError::VoiceNotAllowed(_),
                )),
            ) if external => {
                tracing::warn!(voice = %task.voice, error = %e.log_kind(), "voice sample not made");
                if matches!(e, AudioError::Speech(SpeechError::VoiceNotAllowed(_))) {
                    self.cache.remove_external_voice(&task.voice);
                }
                Ok(Step::Failed(BlockAudioState::Failed))
            }
            Err(
                e @ (AudioError::Speech(SpeechError::Unavailable(_)) | AudioError::Repository(_)),
            ) => Ok(self.sample_back(task, &e, false)),
            Err(e) => {
                task.attempts += 1;
                Ok(self.sample_back(task, &e, true))
            }
        }
    }

    /// Puts a sample back after a failed try. A try that used an attempt is
    /// retried at the end of the line until `max_attempts`; one that did not
    /// (engine down) goes first again and the worker backs off.
    fn sample_back(&self, task: SampleTask, cause: &AudioError, used_attempt: bool) -> Step {
        tracing::warn!(voice = %task.voice, error = %cause.log_kind(), "voice sample not made");
        if !used_attempt {
            self.samples
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push_front(task);
            return Step::Unavailable;
        }
        if task.attempts >= self.settings.max_attempts {
            // Out of attempts: the next start tries again.
            return Step::Failed(BlockAudioState::Failed);
        }
        self.samples
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push_back(task);
        Step::Failed(BlockAudioState::Queued)
    }

    async fn give_back(&self, entry: i64, cause: &AudioError) -> Result<Step, AudioError> {
        tracing::warn!(error = %cause.log_kind(), "audio worker backs off");
        self.queue.release(entry).await?;
        Ok(Step::Unavailable)
    }

    /// The worker loop; spawn it once. Returns only if the task is aborted.
    pub async fn run(self: Arc<Self>) {
        loop {
            match self.recover().await {
                Ok(0) => break,
                Ok(n) => {
                    tracing::info!(entries = n, "audio queue resumed after a restart");
                    break;
                }
                Err(e) => {
                    tracing::error!(error = %e.log_kind(), "audio queue recovery failed");
                    tokio::time::sleep(self.settings.unavailable_backoff).await;
                }
            }
        }
        loop {
            match self.step().await {
                Ok(Step::Idle) => {
                    // A request wakes it; the timeout covers a lost wake-up.
                    let _ =
                        tokio::time::timeout(self.settings.idle_poll, self.wake.notified()).await;
                }
                Ok(Step::Unavailable) => {
                    tokio::time::sleep(self.settings.unavailable_backoff).await;
                }
                Ok(_) => {}
                Err(e) => {
                    tracing::error!(error = %e.log_kind(), "audio worker error");
                    tokio::time::sleep(self.settings.unavailable_backoff).await;
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::Ordering;

    use async_trait::async_trait;
    use domain::{QueuedAudio, RepositoryError};
    use serde_json::json;
    use time::macros::datetime;
    use uuid::Uuid;

    use super::*;
    use crate::audio::ExternalEngine;
    use crate::audio::tests::{FailMode, FakeTts, MemClips, MemStore};
    use crate::fakes::{MemUsers, SeqIds, TestClock};

    struct Row {
        id: i64,
        request: AudioRequest,
        state: BlockAudioState,
        attempts: u32,
        bump: i64,
    }

    /// Same rules as `SqliteAudioQueue` (which has its own tests).
    #[derive(Default)]
    pub(crate) struct MemQueue(
        Mutex<(i64, Vec<Row>)>,
        std::sync::atomic::AtomicBool, // enqueue_fallback fails
    );

    impl MemQueue {
        fn enqueue_in(
            &self,
            lesson: LessonId,
            voice: &str,
            requests: &[AudioRequest],
            front: bool,
            drop_other_voices: bool,
        ) {
            let mut guard = self.0.lock().unwrap();
            let (next_id, rows) = &mut *guard;
            if drop_other_voices {
                rows.retain(|x| {
                    !(x.request.lesson_id == lesson
                        && x.request.voice != voice
                        && x.state == BlockAudioState::Queued)
                });
            }
            for r in requests {
                let same = |x: &Row| {
                    x.request.lesson_id == lesson
                        && x.request.voice == voice
                        && x.request.block_id == r.block_id
                };
                if front {
                    rows.retain(|x| !(same(x) && x.state == BlockAudioState::Failed));
                }
                if !rows.iter().any(same) {
                    *next_id += 1;
                    rows.push(Row {
                        id: *next_id,
                        request: r.clone(),
                        state: BlockAudioState::Queued,
                        attempts: 0,
                        bump: 0,
                    });
                }
            }
            if front {
                let top = rows.iter().map(|x| x.bump).max().unwrap_or(0) + 1;
                for x in rows.iter_mut().filter(|x| {
                    x.request.lesson_id == lesson
                        && x.request.voice == voice
                        && x.state == BlockAudioState::Queued
                }) {
                    x.bump = top;
                }
            }
        }
    }

    #[async_trait]
    impl AudioQueue for MemQueue {
        async fn enqueue(
            &self,
            lesson: LessonId,
            voice: &str,
            requests: &[AudioRequest],
            front: bool,
        ) -> Result<(), RepositoryError> {
            self.enqueue_in(lesson, voice, requests, front, true);
            Ok(())
        }

        async fn enqueue_fallback(
            &self,
            lesson: LessonId,
            voice: &str,
            requests: &[AudioRequest],
        ) -> Result<(), RepositoryError> {
            if self.1.load(Ordering::SeqCst) {
                return Err(RepositoryError::Conflict);
            }
            self.enqueue_in(lesson, voice, requests, true, false);
            Ok(())
        }

        async fn claim_next(&self) -> Result<Option<QueuedAudio>, RepositoryError> {
            let mut guard = self.0.lock().unwrap();
            let next = guard
                .1
                .iter_mut()
                .filter(|x| x.state == BlockAudioState::Queued)
                .min_by_key(|x| (-x.bump, x.id));
            Ok(next.map(|x| {
                x.state = BlockAudioState::Running;
                QueuedAudio {
                    entry: x.id,
                    request: x.request.clone(),
                }
            }))
        }

        async fn complete(&self, entry: i64) -> Result<(), RepositoryError> {
            self.0.lock().unwrap().1.retain(|x| x.id != entry);
            Ok(())
        }

        async fn release(&self, entry: i64) -> Result<(), RepositoryError> {
            for x in &mut self.0.lock().unwrap().1 {
                if x.id == entry && x.state == BlockAudioState::Running {
                    x.state = BlockAudioState::Queued;
                }
            }
            Ok(())
        }

        async fn record_failure(
            &self,
            entry: i64,
            max_attempts: u32,
        ) -> Result<BlockAudioState, RepositoryError> {
            let mut guard = self.0.lock().unwrap();
            let Some(x) = guard.1.iter_mut().find(|x| x.id == entry) else {
                return Ok(BlockAudioState::Failed);
            };
            x.attempts += 1;
            x.state = if x.attempts >= max_attempts {
                BlockAudioState::Failed
            } else {
                BlockAudioState::Queued
            };
            Ok(x.state)
        }

        async fn recover(&self) -> Result<u64, RepositoryError> {
            let mut n = 0;
            for x in &mut self.0.lock().unwrap().1 {
                if x.state == BlockAudioState::Running {
                    x.state = BlockAudioState::Queued;
                    n += 1;
                }
            }
            Ok(n)
        }

        async fn states(
            &self,
            lesson: LessonId,
            voice: &str,
        ) -> Result<HashMap<String, BlockAudioState>, RepositoryError> {
            Ok(self
                .0
                .lock()
                .unwrap()
                .1
                .iter()
                .filter(|x| x.request.lesson_id == lesson && x.request.voice == voice)
                .map(|x| (x.request.block_id.clone(), x.state))
                .collect())
        }
    }

    /// Same rules as `SqliteTtsUsage`.
    #[derive(Default)]
    pub(crate) struct MemUsage(pub(crate) Mutex<HashMap<String, u64>>);

    #[async_trait]
    impl domain::TtsUsage for MemUsage {
        async fn chars_used(&self, month: &str) -> Result<u64, RepositoryError> {
            Ok(self.0.lock().unwrap().get(month).copied().unwrap_or(0))
        }
        async fn add_chars(&self, month: &str, chars: u64) -> Result<(), RepositoryError> {
            *self.0.lock().unwrap().entry(month.to_owned()).or_default() += chars;
            Ok(())
        }
    }

    pub(crate) struct Env {
        pub tts: Arc<FakeTts>,
        /// The external engine (voices `x1`, `x2`), when the env has one.
        pub ext: Option<Arc<FakeTts>>,
        pub usage: Arc<MemUsage>,
        pub clock: Arc<TestClock>,
        pub store: Arc<MemStore>,
        pub queue: Arc<MemQueue>,
        pub cache: Arc<ClipCache>,
        pub preparer: Arc<AudioPreparer>,
        pub worker: Arc<AudioWorker>,
        pub users: Arc<MemUsers>,
    }

    pub(crate) fn env() -> Env {
        build_env(None)
    }

    /// Local engine (voices `a`, `b`) plus an external one (voices `x1`, `x2`)
    /// with a monthly cap of `cap` characters. `default_external` is
    /// `TEACH_ME_TTS_PROVIDER=elevenlabs`.
    pub(crate) fn env_external(cap: u64, default_external: bool) -> Env {
        build_env(Some((cap, default_external)))
    }

    fn build_env(external: Option<(u64, bool)>) -> Env {
        let tts = Arc::new(FakeTts::new("m"));
        let ext = external.map(|_| Arc::new(FakeTts::named("fake-ext", "e1", ["x1", "x2"])));
        let usage = Arc::new(MemUsage::default());
        let clips = Arc::new(MemClips::default());
        let store = Arc::new(MemStore::default());
        let queue = Arc::new(MemQueue::default());
        let users = MemUsers::with_owner();
        let clock = Arc::new(TestClock::new(datetime!(2026-11-13 10:00 UTC)));
        let mut cache = ClipCache::new(
            tts.clone(),
            clips,
            store.clone(),
            clock.clone(),
            Arc::new(SeqIds::default()),
        );
        if let (Some((cap, default_external)), Some(ext)) = (external, &ext) {
            cache = cache.with_external(
                ExternalEngine {
                    synthesizer: ext.clone(),
                    usage: usage.clone(),
                    monthly_chars: cap,
                },
                default_external,
            );
        }
        let cache = Arc::new(cache);
        let (preparer, worker) = AudioPreparer::new(
            cache.clone(),
            queue.clone(),
            users.clone(),
            AudioSettings::default(),
        );
        Env {
            tts,
            ext,
            usage,
            clock,
            store,
            queue,
            cache,
            preparer,
            worker,
            users,
        }
    }

    pub(crate) fn lesson(n: u128) -> LessonId {
        LessonId::new(Uuid::from_u128(n))
    }

    /// A document whose paragraphs `<prefix>1..=n` say "<prefix>N".
    pub(crate) fn doc(prefix: &str, n: usize) -> Value {
        let blocks: Vec<Value> = (1..=n)
            .map(|i| json!({"type": "paragraph", "id": format!("{prefix}{i}"), "text": format!("{prefix}{i}")}))
            .collect();
        json!({"blocks": blocks})
    }

    /// The block ids of `doc(prefix, n)`.
    fn ids(prefix: &str, n: usize) -> Vec<String> {
        (1..=n).map(|i| format!("{prefix}{i}")).collect()
    }

    fn spoken(e: &Env) -> Vec<String> {
        e.tts
            .spoken
            .lock()
            .unwrap()
            .iter()
            .map(|(_, t)| t.clone())
            .collect()
    }

    async fn drain(e: &Env) {
        while e.worker.step().await.unwrap() != Step::Idle {}
    }

    const USER: UserId = UserId::OWNER;

    #[tokio::test]
    async fn blocks_are_made_in_the_order_they_were_requested() {
        let e = env();
        e.preparer
            .prepare(USER, lesson(1), &doc("a", 2), ContentLanguage::It, false)
            .await
            .unwrap();
        e.preparer
            .prepare(USER, lesson(2), &doc("b", 2), ContentLanguage::It, false)
            .await
            .unwrap();
        drain(&e).await;
        assert_eq!(spoken(&e), ["a1", "a2", "b1", "b2"]);
    }

    #[tokio::test]
    async fn the_lesson_opened_last_moves_to_the_front() {
        let e = env();
        e.preparer
            .prepare(USER, lesson(1), &doc("a", 2), ContentLanguage::It, false)
            .await
            .unwrap();
        e.preparer
            .prepare(USER, lesson(2), &doc("b", 2), ContentLanguage::It, false)
            .await
            .unwrap();
        e.preparer
            .prepare(USER, lesson(3), &doc("c", 1), ContentLanguage::It, false)
            .await
            .unwrap();
        // The worker is mid-lesson when the user opens lesson 3, then lesson 2.
        assert_eq!(e.worker.step().await.unwrap(), Step::Made);
        e.preparer
            .prepare(USER, lesson(3), &doc("c", 1), ContentLanguage::It, true)
            .await
            .unwrap();
        e.preparer
            .prepare(USER, lesson(2), &doc("b", 2), ContentLanguage::It, true)
            .await
            .unwrap();
        drain(&e).await;
        assert_eq!(spoken(&e), ["a1", "b1", "b2", "c1", "a2"]);
    }

    #[tokio::test]
    async fn blocks_with_a_clip_are_not_queued_and_a_cached_entry_costs_nothing() {
        let e = env();
        let voice = e.preparer.voice_of(USER).await.unwrap();
        e.cache
            .ensure("a1", &voice, ContentLanguage::It)
            .await
            .unwrap();
        assert_eq!(e.tts.calls.load(Ordering::SeqCst), 1);

        e.preparer
            .prepare(USER, lesson(1), &doc("a", 2), ContentLanguage::It, false)
            .await
            .unwrap();
        assert_eq!(
            e.preparer
                .states(lesson(1), &voice)
                .await
                .unwrap()
                .keys()
                .collect::<Vec<_>>(),
            ["a2"]
        );
        // An entry whose clip appeared after it was queued is done at once.
        e.queue
            .enqueue(
                lesson(1),
                &voice,
                &[AudioRequest {
                    lesson_id: lesson(1),
                    voice: voice.clone(),
                    language: ContentLanguage::It,
                    block_id: "a1".into(),
                    text: "a1".into(),
                }],
                false,
            )
            .await
            .unwrap();
        let mut steps = Vec::new();
        loop {
            let s = e.worker.step().await.unwrap();
            if s == Step::Idle {
                break;
            }
            steps.push(s);
        }
        assert_eq!(steps, [Step::Made, Step::Cached]);
        assert_eq!(spoken(&e), ["a1", "a2"]);
    }

    #[tokio::test]
    async fn preparing_a_finished_lesson_queues_nothing() {
        let e = env();
        e.preparer
            .prepare(USER, lesson(1), &doc("a", 2), ContentLanguage::It, false)
            .await
            .unwrap();
        drain(&e).await;
        e.preparer
            .prepare(USER, lesson(1), &doc("a", 2), ContentLanguage::It, true)
            .await
            .unwrap();
        assert_eq!(e.worker.step().await.unwrap(), Step::Idle);
        let voice = e.preparer.voice_of(USER).await.unwrap();
        assert!(
            e.preparer
                .states(lesson(1), &voice)
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn opening_a_lesson_counts_as_a_use_of_the_clips_it_finds() {
        let e = env();
        e.preparer
            .prepare(USER, lesson(1), &doc("a", 2), ContentLanguage::It, false)
            .await
            .unwrap();
        drain(&e).await;
        let voice = e.preparer.voice_of(USER).await.unwrap();
        let clip = e
            .cache
            .find("a1", &voice, ContentLanguage::It)
            .await
            .unwrap();
        assert!(clip.is_some(), "the fixture's first block text changed");
        let clip = clip.unwrap();
        assert!(!e.cache.is_granted(USER, clip.id).await.unwrap());
        e.preparer
            .prepare(USER, lesson(1), &doc("a", 2), ContentLanguage::It, false)
            .await
            .unwrap();
        assert!(e.cache.is_granted(USER, clip.id).await.unwrap());
    }

    #[tokio::test]
    async fn a_restart_resumes_from_the_first_missing_block() {
        let e = env();
        e.preparer
            .prepare(USER, lesson(1), &doc("a", 3), ContentLanguage::It, false)
            .await
            .unwrap();
        assert_eq!(e.worker.step().await.unwrap(), Step::Made);
        // Killed while making the second one: its entry stays `running`.
        let taken = e.queue.claim_next().await.unwrap().unwrap();
        assert_eq!(taken.request.block_id, "a2");

        // The new process: same queue and clips, a new worker.
        let (_, worker) = AudioPreparer::new(
            e.cache.clone(),
            e.queue.clone(),
            MemUsers::with_owner(),
            AudioSettings::default(),
        );
        assert_eq!(worker.recover().await.unwrap(), 1);
        while worker.step().await.unwrap() != Step::Idle {}
        assert_eq!(spoken(&e), ["a1", "a2", "a3"]);
    }

    #[tokio::test]
    async fn three_failures_leave_the_block_failed_until_the_lesson_is_reopened() {
        let e = env();
        let voice = e.preparer.voice_of(USER).await.unwrap();
        *e.tts.fail.lock().unwrap() = FailMode::Rejects;
        e.preparer
            .prepare(USER, lesson(1), &doc("a", 1), ContentLanguage::It, false)
            .await
            .unwrap();
        assert_eq!(
            e.worker.step().await.unwrap(),
            Step::Failed(BlockAudioState::Queued)
        );
        assert_eq!(
            e.worker.step().await.unwrap(),
            Step::Failed(BlockAudioState::Queued)
        );
        assert_eq!(
            e.worker.step().await.unwrap(),
            Step::Failed(BlockAudioState::Failed)
        );
        assert_eq!(e.worker.step().await.unwrap(), Step::Idle);
        assert_eq!(
            e.preparer.states(lesson(1), &voice).await.unwrap()["a1"],
            BlockAudioState::Failed
        );

        // Not queued again by a trigger that is not an opening.
        e.preparer
            .prepare(USER, lesson(1), &doc("a", 1), ContentLanguage::It, false)
            .await
            .unwrap();
        assert_eq!(e.worker.step().await.unwrap(), Step::Idle);

        // Reopened with a healthy engine.
        *e.tts.fail.lock().unwrap() = FailMode::Never;
        e.preparer
            .prepare(USER, lesson(1), &doc("a", 1), ContentLanguage::It, true)
            .await
            .unwrap();
        assert_eq!(
            e.preparer.states(lesson(1), &voice).await.unwrap()["a1"],
            BlockAudioState::Queued
        );
        assert_eq!(e.worker.step().await.unwrap(), Step::Made);
    }

    #[tokio::test]
    async fn an_engine_that_is_down_burns_no_attempt() {
        let e = env();
        let voice = e.preparer.voice_of(USER).await.unwrap();
        *e.tts.fail.lock().unwrap() = FailMode::Unavailable;
        e.preparer
            .prepare(USER, lesson(1), &doc("a", 1), ContentLanguage::It, false)
            .await
            .unwrap();
        for _ in 0..10 {
            assert_eq!(e.worker.step().await.unwrap(), Step::Unavailable);
        }
        assert_eq!(
            e.preparer.states(lesson(1), &voice).await.unwrap()["a1"],
            BlockAudioState::Queued
        );
        // Back up: the block is made, it was never counted as a failure.
        *e.tts.fail.lock().unwrap() = FailMode::Never;
        assert_eq!(e.worker.step().await.unwrap(), Step::Made);
        assert!(
            e.preparer
                .states(lesson(1), &voice)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(e.store.0.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn the_chosen_voice_counts_and_an_unlisted_one_means_the_default() {
        let e = env();
        assert_eq!(e.preparer.voice_of(USER).await.unwrap(), "a");
        e.users.set_tts_voice(USER, "b").await.unwrap();
        assert_eq!(e.preparer.voice_of(USER).await.unwrap(), "b");
        // The server dropped the voice from its list.
        e.users.set_tts_voice(USER, "gone").await.unwrap();
        assert_eq!(e.preparer.voice_of(USER).await.unwrap(), "a");
    }

    #[tokio::test]
    async fn a_new_voice_drops_the_queued_entries_of_the_old_one_but_not_the_running() {
        let e = env();
        e.preparer
            .prepare(USER, lesson(1), &doc("a", 3), ContentLanguage::It, true)
            .await
            .unwrap();
        // One block is being made in voice "a" when the user changes voice.
        let running = e.queue.claim_next().await.unwrap().unwrap();
        assert_eq!(running.request.block_id, "a1");
        e.users.set_tts_voice(USER, "b").await.unwrap();
        e.preparer
            .prepare(USER, lesson(1), &doc("a", 3), ContentLanguage::It, true)
            .await
            .unwrap();

        let old = e.preparer.states(lesson(1), "a").await.unwrap();
        assert_eq!(old.len(), 1, "{old:?}");
        assert_eq!(old["a1"], BlockAudioState::Running);
        assert_eq!(e.preparer.states(lesson(1), "b").await.unwrap().len(), 3);
        // Another lesson's entries in "a" are not touched.
        e.users.set_tts_voice(USER, "a").await.unwrap();
        e.preparer
            .prepare(USER, lesson(2), &doc("z", 1), ContentLanguage::It, true)
            .await
            .unwrap();
        e.users.set_tts_voice(USER, "b").await.unwrap();
        e.preparer
            .prepare(USER, lesson(1), &doc("a", 3), ContentLanguage::It, true)
            .await
            .unwrap();
        assert_eq!(e.preparer.states(lesson(2), "a").await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn samples_wait_for_the_lessons_and_each_voice_is_made_once() {
        let e = env();
        e.preparer.prepare_samples().await.unwrap();
        e.preparer.prepare_samples().await.unwrap();
        e.preparer
            .prepare(USER, lesson(1), &doc("a", 2), ContentLanguage::It, false)
            .await
            .unwrap();
        drain(&e).await;
        let spoken = e.tts.spoken.lock().unwrap().clone();
        let sample = |v: &str| (v.to_owned(), SAMPLE_TEXT.to_owned());
        assert_eq!(spoken.len(), 4, "{spoken:?}");
        assert_eq!(&spoken[2..], [sample("a"), sample("b")]);
        // Already made: nothing is asked again.
        e.preparer.prepare_samples().await.unwrap();
        drain(&e).await;
        assert_eq!(e.tts.spoken.lock().unwrap().len(), 4);
    }

    #[tokio::test]
    async fn a_sample_the_engine_rejects_is_dropped_after_its_attempts() {
        let e = env();
        *e.tts.fail.lock().unwrap() = FailMode::Rejects;
        e.preparer.prepare_samples().await.unwrap();
        let mut steps = 0;
        while e.worker.step().await.unwrap() != Step::Idle {
            steps += 1;
            assert!(steps <= 6, "the idle loop would spin");
        }
        // Two voices, three attempts each.
        assert_eq!(steps, 6);
    }

    // ---------------------------------------------------- external engine

    fn external_calls(e: &Env) -> usize {
        e.ext.as_ref().unwrap().calls.load(Ordering::SeqCst)
    }

    fn set_external_failure(e: &Env, mode: FailMode) {
        *e.ext.as_ref().unwrap().fail.lock().unwrap() = mode;
    }

    #[tokio::test]
    async fn voices_come_from_both_engines_and_the_provider_picks_the_default() {
        let e = env_external(1000, false);
        let voices = e.cache.voices();
        let ids: Vec<_> = voices.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "x1", "x2"]);
        assert_eq!(e.cache.engine_of("b"), Some("local"));
        assert_eq!(e.cache.engine_of("x2"), Some("elevenlabs"));
        assert_eq!(e.cache.engine_of("nope"), None);
        assert_eq!(e.cache.default_voice(), "a");
        let engines = e.cache.engines();
        assert_eq!(
            engines
                .iter()
                .map(|x| (x.id, x.external, x.default_voice.as_str()))
                .collect::<Vec<_>>(),
            [("local", false, "a"), ("elevenlabs", true, "x1")]
        );
        assert_eq!(env_external(1000, true).cache.default_voice(), "x1");
        // Local only: no external engine listed.
        assert_eq!(env().cache.engines().len(), 1);
    }

    fn ext_voice(id: &str) -> domain::Voice {
        domain::Voice {
            id: id.into(),
            label: id.to_uppercase(),
        }
    }

    #[tokio::test]
    async fn the_external_engine_is_listed_only_while_it_has_voices() {
        let e = env_external(1000, true);
        e.preparer.set_external_voices(vec![]).await.unwrap();
        let ids = |e: &Env| {
            e.cache
                .voices()
                .iter()
                .map(|v| v.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&e), ["a", "b"]);
        assert_eq!(e.cache.engines().len(), 1);
        // The server default is the external one, which has nothing: local.
        assert_eq!(e.cache.default_voice(), "a");

        e.preparer
            .set_external_voices(vec![ext_voice("x2"), ext_voice("x1")])
            .await
            .unwrap();
        assert_eq!(ids(&e), ["a", "b", "x2", "x1"]);
        let engines = e.cache.engines();
        assert_eq!(engines.len(), 2);
        assert_eq!(engines[1].default_voice, "x2");
        assert_eq!(e.cache.default_voice(), "x2");
        assert_eq!(e.cache.engine_of("x1"), Some("elevenlabs"));
    }

    #[tokio::test]
    async fn a_removed_voice_is_unknown_and_loses_its_sample_exemption() {
        let e = env_external(1000, false);
        let clip = e
            .cache
            .ensure(SAMPLE_TEXT, "x2", SAMPLE_LANGUAGE)
            .await
            .unwrap();
        assert!(e.cache.is_sample(&clip));
        e.preparer
            .set_external_voices(vec![ext_voice("x1")])
            .await
            .unwrap();
        assert_eq!(e.cache.engine_of("x2"), None);
        assert!(!e.cache.is_external_voice("x2"));
        assert_eq!(e.preparer.effective_voice(Some("x2")), "a");
        assert!(!e.cache.is_sample(&clip));
    }

    #[tokio::test]
    async fn samples_are_queued_only_for_the_voices_that_are_new() {
        let e = env_external(1000, false);
        e.preparer.set_external_voices(vec![]).await.unwrap();
        drain(&e).await;
        assert_eq!(external_calls(&e), 0);

        e.preparer
            .set_external_voices(vec![ext_voice("x1")])
            .await
            .unwrap();
        drain(&e).await;
        assert_eq!(external_calls(&e), 1);

        // x1 has its sample; only x2 is made. Asking twice queues nothing twice.
        let both = vec![ext_voice("x1"), ext_voice("x2")];
        e.preparer.set_external_voices(both.clone()).await.unwrap();
        e.preparer.set_external_voices(both).await.unwrap();
        drain(&e).await;
        assert_eq!(external_calls(&e), 2);

        // A voice dropped before its turn is not made.
        e.preparer
            .set_external_voices(vec![ext_voice("x1"), ext_voice("x3")])
            .await
            .unwrap();
        e.preparer
            .set_external_voices(vec![ext_voice("x1")])
            .await
            .unwrap();
        drain(&e).await;
        assert_eq!(external_calls(&e), 2);
    }

    #[tokio::test]
    async fn a_voice_uses_the_key_of_its_own_engine() {
        let e = env_external(1000, false);
        let local = e
            .cache
            .ensure("Ciao.", "a", ContentLanguage::It)
            .await
            .unwrap();
        let ext = e
            .cache
            .ensure("Ciao.", "x1", ContentLanguage::It)
            .await
            .unwrap();
        assert_ne!(local.key, ext.key);
        assert_eq!(e.tts.calls.load(Ordering::SeqCst), 1);
        assert_eq!(external_calls(&e), 1);
        // Each voice finds only its own clip; the other one is the fallback.
        assert_eq!(
            e.cache
                .find("Ciao.", "x1", ContentLanguage::It)
                .await
                .unwrap(),
            Some(ext.clone())
        );
        assert_eq!(
            e.cache
                .find("Ciao.", "x2", ContentLanguage::It)
                .await
                .unwrap(),
            None
        );
        assert!(!e.cache.is_sample(&ext));
        e.cache
            .ensure(SAMPLE_TEXT, "x2", SAMPLE_LANGUAGE)
            .await
            .unwrap();
        let sample = e
            .cache
            .find(SAMPLE_TEXT, "x2", SAMPLE_LANGUAGE)
            .await
            .unwrap()
            .unwrap();
        assert!(e.cache.is_sample(&sample));
    }

    #[tokio::test]
    async fn the_cap_is_checked_before_the_call_and_counted_after_it() {
        let e = env_external(10, false);
        e.cache
            .ensure("12345", "x1", ContentLanguage::It)
            .await
            .unwrap();
        assert_eq!(e.usage.0.lock().unwrap()["2026-11"], 5);
        // Local speech is not counted.
        e.cache
            .ensure("Local text.", "a", ContentLanguage::It)
            .await
            .unwrap();
        assert_eq!(e.usage.0.lock().unwrap()["2026-11"], 5);

        let err = e
            .cache
            .ensure("123456", "x1", ContentLanguage::It)
            .await
            .unwrap_err();
        assert!(matches!(err, AudioError::CapReached), "{err:?}");
        assert_eq!(external_calls(&e), 1, "no call past the cap");
        assert!(!e.cache.cap_reached().await.unwrap());

        // Exactly up to the cap is allowed.
        e.cache
            .ensure("abcde", "x1", ContentLanguage::It)
            .await
            .unwrap();
        assert!(e.cache.cap_reached().await.unwrap());

        // A failed call is not counted; a clip already made costs nothing.
        e.cache
            .ensure("12345", "x1", ContentLanguage::It)
            .await
            .unwrap();
        assert_eq!(external_calls(&e), 2);

        // The next UTC month starts from zero.
        advance_clock(&e, time::Duration::days(20));
        assert!(!e.cache.cap_reached().await.unwrap());
        e.cache
            .ensure("123456", "x1", ContentLanguage::It)
            .await
            .unwrap();
        assert_eq!(e.usage.0.lock().unwrap()["2026-12"], 6);
    }

    fn advance_clock(e: &Env, by: time::Duration) {
        *e.clock.0.lock().unwrap() += by;
    }

    #[tokio::test]
    async fn a_failed_external_call_is_not_counted() {
        let e = env_external(100, false);
        set_external_failure(&e, FailMode::Rejects);
        e.cache
            .ensure("12345", "x1", ContentLanguage::It)
            .await
            .unwrap_err();
        assert!(e.usage.0.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn external_samples_count_and_stop_quietly_at_the_cap() {
        let e = env_external(1000, false);
        e.preparer.prepare_samples().await.unwrap();
        drain(&e).await;
        assert_eq!(external_calls(&e), 2);
        assert_eq!(
            e.usage.0.lock().unwrap()["2026-11"],
            2 * SAMPLE_TEXT.chars().count() as u64
        );

        let e = env_external(0, false);
        e.preparer.prepare_samples().await.unwrap();
        let mut steps = Vec::new();
        loop {
            let step = e.worker.step().await.unwrap();
            if step == Step::Idle {
                break;
            }
            steps.push(step);
        }
        // Two local samples made; the two external ones dropped, no back-off.
        assert_eq!(
            steps,
            [
                Step::Made,
                Step::Made,
                Step::Failed(BlockAudioState::Failed),
                Step::Failed(BlockAudioState::Failed)
            ]
        );
        assert_eq!(external_calls(&e), 0);
    }

    #[tokio::test]
    async fn an_unavailable_external_engine_fails_the_block_at_once_and_the_local_one_takes_it() {
        let e = env_external(1000, true);
        set_external_failure(&e, FailMode::Unavailable);
        e.preparer
            .request(
                USER,
                lesson(1),
                &doc("a", 2),
                ContentLanguage::It,
                &ids("a", 2),
            )
            .await
            .unwrap();
        assert_eq!(
            e.worker.step().await.unwrap(),
            Step::Failed(BlockAudioState::Failed)
        );
        let ext = e.preparer.states(lesson(1), "x1").await.unwrap();
        assert_eq!(ext["a1"], BlockAudioState::Failed);
        assert_eq!(
            ext["a2"],
            BlockAudioState::Queued,
            "other blocks stay queued"
        );
        let local = e.preparer.states(lesson(1), "a").await.unwrap();
        assert_eq!(local["a1"], BlockAudioState::Queued);

        // The local block is ahead of the rest of the line, under its own key.
        assert_eq!(e.worker.step().await.unwrap(), Step::Made);
        assert_eq!(
            *e.tts.spoken.lock().unwrap(),
            [("a".to_owned(), "a1".to_owned())]
        );
        assert!(
            e.cache
                .find("a1", "a", ContentLanguage::It)
                .await
                .unwrap()
                .is_some()
        );
        assert!(
            e.cache
                .find("a1", "x1", ContentLanguage::It)
                .await
                .unwrap()
                .is_none()
        );

        // The second block does the same; nothing is ever released or retried.
        assert_eq!(
            e.worker.step().await.unwrap(),
            Step::Failed(BlockAudioState::Failed)
        );
        assert_eq!(e.worker.step().await.unwrap(), Step::Made);
        assert_eq!(e.worker.step().await.unwrap(), Step::Idle);
        assert_eq!(external_calls(&e), 2);
        assert!(
            e.cache
                .find("a2", "a", ContentLanguage::It)
                .await
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn a_block_of_a_dropped_external_voice_goes_to_the_local_voice() {
        let e = env_external(1000, true);
        e.preparer
            .request(
                USER,
                lesson(1),
                &doc("a", 2),
                ContentLanguage::It,
                &ids("a", 2),
            )
            .await
            .unwrap();
        e.preparer.set_external_voices(vec![]).await.unwrap();
        drain(&e).await;
        assert_eq!(external_calls(&e), 0);
        let spoken: Vec<_> = e
            .tts
            .spoken
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, t)| t.starts_with('a'))
            .cloned()
            .collect();
        assert_eq!(
            spoken,
            [
                ("a".to_owned(), "a1".to_owned()),
                ("a".to_owned(), "a2".to_owned())
            ],
            "the local engine only saw the local default voice"
        );
        assert!(e.preparer.states(lesson(1), "x1").await.unwrap().is_empty());
        for t in ["a1", "a2"] {
            assert!(
                e.cache
                    .find(t, "a", ContentLanguage::It)
                    .await
                    .unwrap()
                    .is_some()
            );
        }
    }

    #[tokio::test]
    async fn before_the_first_list_an_external_entry_waits_and_then_is_spoken_by_the_engine() {
        let e = env_external(1000, false);
        let request = AudioRequest {
            lesson_id: lesson(1),
            voice: "x9".to_owned(),
            language: ContentLanguage::It,
            block_id: "a1".to_owned(),
            text: "a1".to_owned(),
        };
        e.queue
            .enqueue(lesson(1), "x9", &[request], false)
            .await
            .unwrap();
        assert_eq!(e.worker.step().await.unwrap(), Step::Unavailable);
        assert_eq!(
            e.preparer.states(lesson(1), "x9").await.unwrap()["a1"],
            BlockAudioState::Queued
        );
        assert_eq!(external_calls(&e), 0);
        assert!(e.tts.spoken.lock().unwrap().is_empty());

        e.preparer
            .set_external_voices(vec![domain::Voice {
                id: "x9".to_owned(),
                label: "Nine".to_owned(),
            }])
            .await
            .unwrap();
        // The attempt count stayed at zero: the first real try still works.
        assert_eq!(e.worker.step().await.unwrap(), Step::Made);
        assert_eq!(external_calls(&e), 1);
        assert!(
            e.cache
                .find("a1", "x9", ContentLanguage::It)
                .await
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn past_the_grace_period_with_no_list_the_block_goes_to_the_local_voice() {
        let e = env_external(1000, false);
        let request = AudioRequest {
            lesson_id: lesson(1),
            voice: "x9".to_owned(),
            language: ContentLanguage::It,
            block_id: "a1".to_owned(),
            text: "a1".to_owned(),
        };
        e.queue
            .enqueue(lesson(1), "x9", &[request], false)
            .await
            .unwrap();
        *e.clock.0.lock().unwrap() +=
            crate::audio::EXTERNAL_LIST_GRACE - time::Duration::seconds(1);
        assert_eq!(e.worker.step().await.unwrap(), Step::Unavailable);
        *e.clock.0.lock().unwrap() += time::Duration::seconds(2);
        assert_eq!(e.worker.step().await.unwrap(), Step::Cached);
        assert!(e.preparer.states(lesson(1), "x9").await.unwrap().is_empty());
        assert_eq!(e.worker.step().await.unwrap(), Step::Made);
        assert_eq!(external_calls(&e), 0);
        let spoken = e.tts.spoken.lock().unwrap().clone();
        assert_eq!(spoken, [("a".to_owned(), "a1".to_owned())]);
    }

    #[tokio::test]
    async fn an_unknown_voice_from_the_external_engine_falls_back_without_an_attempt() {
        let e = env_external(1000, true);
        e.preparer
            .request(
                USER,
                lesson(1),
                &doc("a", 1),
                ContentLanguage::It,
                &ids("a", 1),
            )
            .await
            .unwrap();
        set_external_failure(&e, FailMode::UnknownVoice);
        assert_eq!(e.worker.step().await.unwrap(), Step::Cached);
        assert!(e.preparer.states(lesson(1), "x1").await.unwrap().is_empty());
        set_external_failure(&e, FailMode::Never);
        assert_eq!(e.worker.step().await.unwrap(), Step::Made);
        assert_eq!(e.tts.spoken.lock().unwrap().len(), 1);
    }

    fn external_ids(e: &Env) -> Vec<String> {
        e.cache
            .voices()
            .into_iter()
            .filter(|v| v.id.starts_with('x'))
            .map(|v| v.id)
            .collect()
    }

    fn listed_external() -> Vec<domain::Voice> {
        ["x1", "x2"]
            .map(|id| domain::Voice {
                id: id.into(),
                label: id.to_uppercase(),
            })
            .into()
    }

    #[tokio::test]
    async fn a_402_on_a_sample_removes_the_voice_until_the_next_refresh() {
        let e = env_external(1000, false);
        e.preparer.prepare_samples().await.unwrap();
        set_external_failure(&e, FailMode::NotAllowed);
        let mut steps = Vec::new();
        loop {
            let step = e.worker.step().await.unwrap();
            if step == Step::Idle {
                break;
            }
            steps.push(step);
        }
        assert_eq!(external_calls(&e), 2, "one try per voice, no retry");
        assert_eq!(external_ids(&e), Vec::<String>::new());
        assert_eq!(e.cache.default_voice(), "a", "default recomputed");
        assert_eq!(e.cache.engine_of("x1"), None);

        set_external_failure(&e, FailMode::Never);
        e.preparer
            .set_external_voices(listed_external())
            .await
            .unwrap();
        assert_eq!(external_ids(&e), ["x1", "x2"]);
    }

    #[tokio::test]
    async fn a_402_on_a_block_removes_the_voice_and_the_local_voice_takes_the_block() {
        let e = env_external(1000, true);
        e.preparer
            .request(
                USER,
                lesson(1),
                &doc("a", 1),
                ContentLanguage::It,
                &ids("a", 1),
            )
            .await
            .unwrap();
        set_external_failure(&e, FailMode::NotAllowed);
        assert_eq!(
            e.worker.step().await.unwrap(),
            Step::Failed(BlockAudioState::Failed)
        );
        assert_eq!(external_ids(&e), ["x2"]);
        assert_eq!(e.worker.step().await.unwrap(), Step::Made);
        assert_eq!(
            *e.tts.spoken.lock().unwrap(),
            [("a".to_owned(), "a1".to_owned())]
        );
        e.preparer
            .set_external_voices(listed_external())
            .await
            .unwrap();
        assert_eq!(external_ids(&e), ["x1", "x2"]);
    }

    #[tokio::test]
    async fn an_unavailable_engine_does_not_remove_the_voice() {
        let e = env_external(1000, true);
        e.preparer
            .request(
                USER,
                lesson(1),
                &doc("a", 1),
                ContentLanguage::It,
                &ids("a", 1),
            )
            .await
            .unwrap();
        set_external_failure(&e, FailMode::Unavailable);
        e.worker.step().await.unwrap();
        assert_eq!(external_ids(&e), ["x1", "x2"]);
    }

    #[tokio::test]
    async fn a_reached_cap_falls_back_without_calling_the_engine() {
        let e = env_external(0, true);
        e.preparer
            .request(
                USER,
                lesson(1),
                &doc("a", 1),
                ContentLanguage::It,
                &ids("a", 1),
            )
            .await
            .unwrap();
        assert_eq!(
            e.worker.step().await.unwrap(),
            Step::Failed(BlockAudioState::Failed)
        );
        assert_eq!(external_calls(&e), 0);
        assert_eq!(e.worker.step().await.unwrap(), Step::Made);
        assert!(
            e.cache
                .find("a1", "a", ContentLanguage::It)
                .await
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn the_attempt_that_uses_the_last_try_falls_back() {
        let e = env_external(1000, true);
        set_external_failure(&e, FailMode::Rejects);
        e.preparer
            .request(
                USER,
                lesson(1),
                &doc("a", 1),
                ContentLanguage::It,
                &ids("a", 1),
            )
            .await
            .unwrap();
        for expected in [BlockAudioState::Queued, BlockAudioState::Queued] {
            assert_eq!(e.worker.step().await.unwrap(), Step::Failed(expected));
            assert!(e.preparer.states(lesson(1), "a").await.unwrap().is_empty());
        }
        assert_eq!(
            e.worker.step().await.unwrap(),
            Step::Failed(BlockAudioState::Failed)
        );
        assert_eq!(
            e.preparer.states(lesson(1), "a").await.unwrap()["a1"],
            BlockAudioState::Queued
        );
        assert_eq!(e.worker.step().await.unwrap(), Step::Made);
    }

    #[tokio::test]
    async fn no_fallback_is_queued_when_the_local_clip_exists() {
        let e = env_external(1000, true);
        e.cache
            .ensure("a1", "a", ContentLanguage::It)
            .await
            .unwrap();
        set_external_failure(&e, FailMode::Unavailable);
        e.preparer
            .request(
                USER,
                lesson(1),
                &doc("a", 1),
                ContentLanguage::It,
                &ids("a", 1),
            )
            .await
            .unwrap();
        e.worker.step().await.unwrap();
        assert!(e.preparer.states(lesson(1), "a").await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_reroute_that_cannot_queue_the_fallback_loses_no_block() {
        let e = env_external(1000, true);
        e.preparer
            .request(
                USER,
                lesson(1),
                &doc("a", 1),
                ContentLanguage::It,
                &ids("a", 1),
            )
            .await
            .unwrap();
        e.preparer.set_external_voices(vec![]).await.unwrap();
        e.queue.1.store(true, Ordering::SeqCst);
        assert_eq!(e.worker.step().await.unwrap(), Step::Unavailable);
        assert_eq!(
            e.preparer.states(lesson(1), "x1").await.unwrap()["a1"],
            BlockAudioState::Queued,
            "the entry is back, no attempt used"
        );
        e.queue.1.store(false, Ordering::SeqCst);
        assert_eq!(e.worker.step().await.unwrap(), Step::Cached);
        assert_eq!(e.worker.step().await.unwrap(), Step::Made);
        assert!(
            e.cache
                .find("a1", "a", ContentLanguage::It)
                .await
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn without_an_external_engine_a_persisted_external_voice_goes_to_the_local_voice() {
        let e = env();
        let request = AudioRequest {
            lesson_id: lesson(1),
            voice: "elevenlabs.x9".to_owned(),
            language: ContentLanguage::It,
            block_id: "a1".to_owned(),
            text: "a1".to_owned(),
        };
        e.queue
            .enqueue(lesson(1), "elevenlabs.x9", &[request], false)
            .await
            .unwrap();
        // No grace wait: there is no list to wait for.
        assert_eq!(e.worker.step().await.unwrap(), Step::Cached);
        assert!(
            e.preparer
                .states(lesson(1), "elevenlabs.x9")
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(e.worker.step().await.unwrap(), Step::Made);
        assert_eq!(
            *e.tts.spoken.lock().unwrap(),
            [("a".to_owned(), "a1".to_owned())]
        );
    }

    #[tokio::test]
    async fn a_local_voice_keeps_the_backoff_even_with_an_external_engine() {
        let e = env_external(1000, false);
        *e.tts.fail.lock().unwrap() = FailMode::Unavailable;
        e.preparer
            .prepare(USER, lesson(1), &doc("a", 1), ContentLanguage::It, false)
            .await
            .unwrap();
        assert_eq!(e.worker.step().await.unwrap(), Step::Unavailable);
        assert_eq!(
            e.preparer.states(lesson(1), "a").await.unwrap()["a1"],
            BlockAudioState::Queued
        );
    }

    // ---- audio on demand (ADR 0025 update 2026-12-08)

    fn ids_of(e: &Env, lesson_id: LessonId, voice: &str) -> impl Future<Output = Vec<String>> {
        let preparer = e.preparer.clone();
        let voice = voice.to_owned();
        async move {
            let mut ids: Vec<String> = preparer
                .states(lesson_id, &voice)
                .await
                .unwrap()
                .into_keys()
                .collect();
            ids.sort();
            ids
        }
    }

    #[tokio::test]
    async fn preparing_queues_nothing_for_an_external_voice_but_grants_the_clips_found() {
        let e = env_external(1000, true);
        let clip = e
            .cache
            .ensure("a1", "x1", ContentLanguage::It)
            .await
            .unwrap();
        e.preparer
            .prepare(USER, lesson(1), &doc("a", 2), ContentLanguage::It, false)
            .await
            .unwrap();
        e.preparer
            .prepare(USER, lesson(1), &doc("a", 2), ContentLanguage::It, true)
            .await
            .unwrap();
        assert_eq!(ids_of(&e, lesson(1), "x1").await, Vec::<String>::new());
        assert_eq!(e.worker.step().await.unwrap(), Step::Idle);
        assert!(e.cache.is_granted(USER, clip.id).await.unwrap());
    }

    #[tokio::test]
    async fn a_request_queues_the_listed_blocks_ahead_of_every_other_entry() {
        let e = env_external(1000, true);
        e.queue
            .enqueue(
                lesson(9),
                "x1",
                &[AudioRequest {
                    lesson_id: lesson(9),
                    voice: "x1".into(),
                    language: ContentLanguage::It,
                    block_id: "z1".into(),
                    text: "z1".into(),
                }],
                false,
            )
            .await
            .unwrap();
        // Two requests for lesson 1; the repeated and unlisted ids are harmless.
        e.preparer
            .request(
                USER,
                lesson(1),
                &doc("a", 3),
                ContentLanguage::It,
                &["a2".into(), "a2".into()],
            )
            .await
            .unwrap();
        e.preparer
            .request(
                USER,
                lesson(2),
                &doc("b", 3),
                ContentLanguage::It,
                &["b3".into()],
            )
            .await
            .unwrap();
        assert_eq!(ids_of(&e, lesson(1), "x1").await, ["a2"]);
        drain(&e).await;
        assert_eq!(
            e.ext
                .as_ref()
                .unwrap()
                .spoken
                .lock()
                .unwrap()
                .iter()
                .map(|(_, t)| t.clone())
                .collect::<Vec<_>>(),
            ["b3", "a2", "z1"]
        );
    }

    #[tokio::test]
    async fn a_request_starts_a_failed_block_over_and_leaves_a_ready_one_alone() {
        let e = env_external(1000, true);
        e.cache
            .ensure("a2", "x1", ContentLanguage::It)
            .await
            .unwrap();
        let ask = ids("a", 2);
        e.preparer
            .request(USER, lesson(1), &doc("a", 2), ContentLanguage::It, &ask)
            .await
            .unwrap();
        // Only the block with no clip is queued.
        assert_eq!(ids_of(&e, lesson(1), "x1").await, ["a1"]);

        set_external_failure(&e, FailMode::Unavailable);
        assert_eq!(
            e.worker.step().await.unwrap(),
            Step::Failed(BlockAudioState::Failed)
        );
        assert_eq!(
            e.preparer.states(lesson(1), "x1").await.unwrap()["a1"],
            BlockAudioState::Failed
        );

        // Asking again starts it over, with no attempts used.
        set_external_failure(&e, FailMode::Never);
        e.preparer
            .request(USER, lesson(1), &doc("a", 2), ContentLanguage::It, &ask)
            .await
            .unwrap();
        assert_eq!(
            e.preparer.states(lesson(1), "x1").await.unwrap()["a1"],
            BlockAudioState::Queued
        );
        assert_eq!(e.worker.step().await.unwrap(), Step::Made);
        assert!(e.preparer.states(lesson(1), "x1").await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_request_works_for_a_local_voice_too() {
        let e = env();
        e.preparer
            .prepare(USER, lesson(1), &doc("a", 2), ContentLanguage::It, false)
            .await
            .unwrap();
        e.preparer
            .prepare(USER, lesson(2), &doc("b", 2), ContentLanguage::It, false)
            .await
            .unwrap();
        e.preparer
            .request(
                USER,
                lesson(2),
                &doc("b", 2),
                ContentLanguage::It,
                &["b2".into()],
            )
            .await
            .unwrap();
        drain(&e).await;
        assert_eq!(spoken(&e), ["b1", "b2", "a1", "a2"]);
    }
}
