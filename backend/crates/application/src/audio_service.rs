//! What the user can ask of read-aloud: the manifest of a lesson, the voices,
//! the choice of voice and the permission to read a clip
//! (`docs/contracts/audio.md` §3, §4, §5).
//!
//! The manifest queues nothing: the opening of a lesson does it for local
//! voices and the request of the user for every voice
//! ([`crate::AudioPreparer`]). With no engine configured the service is built
//! without a preparer and every answer is the "feature off" one.

use std::collections::HashMap;
use std::sync::Arc;

use domain::{
    BlockAudioState, Clip, ClipId, IssueKind, LessonId, LessonRepository, TopicRepository, User,
    UserId, UserRepository, ValidationIssue, Voice, readable_blocks,
};

use crate::audio::{AudioError, ENGINE_LOCAL, EngineSummary, SAMPLE_LANGUAGE, SAMPLE_TEXT};
use crate::audio_queue::AudioPreparer;
use crate::error::{AppError, ConflictReason};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManifestStatus {
    Ready,
    Pending,
    Failed,
    /// The user's voice is external and nothing was asked for this block yet:
    /// no clip in that voice, no queue entry (`audio.md` §3).
    OnRequest,
}

/// Most blocks one audio request may name (`audio.md` §3.1).
pub const MAX_REQUESTED_BLOCKS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestClip {
    pub id: ClipId,
    pub voice: String,
    pub duration_ms: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestBlock {
    pub block_id: String,
    pub status: ManifestStatus,
    pub clip: Option<ManifestClip>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// The user's current voice; `None` with the feature off.
    pub voice: Option<String>,
    pub blocks: Vec<ManifestBlock>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceEntry {
    pub voice: Voice,
    /// The engine the voice belongs to (`local` or `elevenlabs`).
    pub engine: &'static str,
    /// The clip of the fixed sample sentence, once it is made.
    pub sample: Option<ClipId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceList {
    pub available: bool,
    /// The server default voice (the one of `TEACH_ME_TTS_PROVIDER`).
    pub default_voice: Option<String>,
    /// The active engines, the local one first; empty with the feature off.
    pub engines: Vec<EngineSummary>,
    pub voices: Vec<VoiceEntry>,
}

/// A clip the user may read, with the size of its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipAccess {
    pub clip: Clip,
    pub size: u64,
}

fn storage(e: AudioError) -> AppError {
    match e {
        AudioError::Repository(domain::RepositoryError::NotFound) => AppError::NotFound,
        other => AppError::Storage(Box::new(other)),
    }
}

pub struct AudioService {
    audio: Option<Arc<AudioPreparer>>,
    lessons: Arc<dyn LessonRepository>,
    topics: Arc<dyn TopicRepository>,
    users: Arc<dyn UserRepository>,
}

impl AudioService {
    #[must_use]
    pub fn new(
        audio: Option<Arc<AudioPreparer>>,
        lessons: Arc<dyn LessonRepository>,
        topics: Arc<dyn TopicRepository>,
        users: Arc<dyn UserRepository>,
    ) -> Self {
        Self {
            audio,
            lessons,
            topics,
            users,
        }
    }

    /// The `tts_voice` of a `User` response: the saved voice if the server
    /// still lists it, else the default; `None` with the feature off.
    #[must_use]
    pub fn effective_voice(&self, user: &User) -> Option<String> {
        self.audio
            .as_ref()
            .map(|a| a.effective_voice(user.tts_voice.as_deref()))
    }

    pub async fn voices(&self) -> Result<VoiceList, AppError> {
        let Some(audio) = &self.audio else {
            return Ok(VoiceList {
                available: false,
                default_voice: None,
                engines: Vec::new(),
                voices: Vec::new(),
            });
        };
        let cache = audio.cache();
        let mut voices = Vec::new();
        for voice in cache.voices() {
            let sample = cache
                .find(SAMPLE_TEXT, &voice.id, SAMPLE_LANGUAGE)
                .await
                .map_err(storage)?
                .map(|c| c.id);
            voices.push(VoiceEntry {
                voice: voice.clone(),
                engine: cache.engine_of(&voice.id).unwrap_or(ENGINE_LOCAL),
                sample,
            });
        }
        Ok(VoiceList {
            available: true,
            default_voice: Some(cache.default_voice()),
            engines: cache.engines(),
            voices,
        })
    }

    /// Saves the user's voice. Choosing does not queue anything: lessons are
    /// made when they are opened.
    pub async fn set_voice(&self, user: UserId, voice: &str) -> Result<User, AppError> {
        // Off is checked before the value: there is no list to check against.
        let Some(audio) = &self.audio else {
            return Err(AppError::Conflict(ConflictReason::ReadAloudOff));
        };
        if !audio.cache().voices().iter().any(|v| v.id == voice) {
            return Err(AppError::validation(ValidationIssue::new(
                "voice",
                IssueKind::UnknownVoice,
            )));
        }
        self.users.set_tts_voice(user, voice).await?;
        self.users.get(user).await?.ok_or(AppError::NotFound)
    }

    /// The audio state of every readable block of a lesson. Records that the
    /// user may read each clip it names. Never queues.
    pub async fn manifest(&self, user: UserId, lesson: LessonId) -> Result<Manifest, AppError> {
        // Ownership first, so a lesson of someone else is `404` on any server.
        let stored = self
            .lessons
            .get(user, lesson)
            .await?
            .ok_or(AppError::NotFound)?;
        self.manifest_of(user, lesson, &stored).await
    }

    /// The user asks to hear `block_ids` (`audio.md` §3.1): the blocks with
    /// no clip in their voice go to the front of the queue. Answers with the
    /// manifest. Checked in this order: the lesson is the user's (`NotFound`),
    /// the feature is on (`Conflict`), then the ids (`Validation`).
    pub async fn request_audio(
        &self,
        user: UserId,
        lesson: LessonId,
        block_ids: &[String],
    ) -> Result<Manifest, AppError> {
        let stored = self
            .lessons
            .get(user, lesson)
            .await?
            .ok_or(AppError::NotFound)?;
        let Some(audio) = &self.audio else {
            return Err(AppError::Conflict(ConflictReason::ReadAloudOff));
        };
        // Duplicates collapse before the count; collecting stops one past the
        // limit, so a huge list costs no more than a short one.
        let mut distinct: Vec<String> = Vec::new();
        for id in block_ids {
            if !distinct.contains(id) {
                distinct.push(id.clone());
                if distinct.len() > MAX_REQUESTED_BLOCKS {
                    break;
                }
            }
        }
        let issue = |kind| AppError::validation(ValidationIssue::new("block_ids", kind));
        if distinct.is_empty() {
            return Err(issue(IssueKind::TooShort));
        }
        if distinct.len() > MAX_REQUESTED_BLOCKS {
            return Err(issue(IssueKind::TooLong));
        }
        let readable = readable_blocks(&stored.document);
        if distinct
            .iter()
            .any(|id| !readable.iter().any(|b| &b.block_id == id))
        {
            return Err(issue(IssueKind::Invalid));
        }
        let language = self.language_of(user, &stored).await?;
        audio
            .request(user, lesson, &stored.document, language, &distinct)
            .await
            .map_err(storage)?;
        self.manifest_of(user, lesson, &stored).await
    }

    /// The voice speaks the language of the lesson's topic.
    async fn language_of(
        &self,
        user: UserId,
        stored: &domain::StoredLesson,
    ) -> Result<domain::ContentLanguage, AppError> {
        Ok(self
            .topics
            .get(user, stored.lesson.topic_id)
            .await?
            .ok_or(AppError::NotFound)?
            .language)
    }

    async fn manifest_of(
        &self,
        user: UserId,
        lesson: LessonId,
        stored: &domain::StoredLesson,
    ) -> Result<Manifest, AppError> {
        let Some(audio) = &self.audio else {
            return Ok(Manifest {
                voice: None,
                blocks: Vec::new(),
            });
        };
        let cache = audio.cache();
        let language = self.language_of(user, stored).await?;
        let voice = audio.voice_of(user).await.map_err(storage)?;
        let queued = audio.states(lesson, &voice).await.map_err(storage)?;
        // After an instant fallback the external entry is `failed` while the
        // local one is still on its way: the app must keep polling (ADR 0025 §4).
        let local_voice = cache.local_default_voice();
        let external = cache.is_external_voice(&voice);
        let fallback = if external {
            audio.states(lesson, &local_voice).await.map_err(storage)?
        } else {
            HashMap::default()
        };

        // From the first `find` to the grant: the cleanup must not delete a
        // clip this manifest is about to promise (`ClipCache::clean_up`).
        let _held = cache.hold().await;
        let mut blocks = Vec::new();
        let mut shown = Vec::new();
        for block in readable_blocks(&stored.document) {
            let (status, clip) = if let Some(clip) = cache
                .find(&block.text, &voice, language)
                .await
                .map_err(storage)?
            {
                (ManifestStatus::Ready, Some(clip))
            } else {
                let other = cache
                    .find_other_voice(&block.text, &voice, language)
                    .await
                    .map_err(storage)?;
                let fallback_coming = other.is_none()
                    && matches!(
                        fallback.get(&block.block_id),
                        Some(BlockAudioState::Queued | BlockAudioState::Running)
                    );
                let state = match queued.get(&block.block_id) {
                    Some(BlockAudioState::Failed) if !fallback_coming => ManifestStatus::Failed,
                    // An external voice is never queued by itself: with no
                    // entry in that voice the block waits for a request, even
                    // if an entry of another voice (made before the user
                    // changed voice) is still queued.
                    None if external => ManifestStatus::OnRequest,
                    // Queued, running, never asked for yet (local voice), or
                    // failed with its local fallback still being made.
                    _ => ManifestStatus::Pending,
                };
                (state, other)
            };
            if let Some(clip) = &clip {
                shown.push(clip.id);
            }
            blocks.push(ManifestBlock {
                block_id: block.block_id,
                status,
                clip: clip.map(|c| ManifestClip {
                    id: c.id,
                    voice: c.voice,
                    duration_ms: c.duration_ms,
                }),
            });
        }
        cache.grant(user, &shown).await.map_err(storage)?;
        Ok(Manifest {
            voice: Some(voice),
            blocks,
        })
    }

    /// The clip, if `user` may read it: a voice sample, or one a manifest of
    /// theirs named. Anything else, and a clip whose file is gone, is `NotFound`.
    pub async fn clip(&self, user: UserId, id: ClipId) -> Result<ClipAccess, AppError> {
        let audio = self.audio.as_ref().ok_or(AppError::NotFound)?;
        let cache = audio.cache();
        let clip = cache
            .get(id)
            .await
            .map_err(storage)?
            .ok_or(AppError::NotFound)?;
        let allowed =
            cache.is_sample(&clip) || cache.is_granted(user, id).await.map_err(storage)?;
        if !allowed {
            return Err(AppError::NotFound);
        }
        let size = cache
            .file_size(id)
            .await
            .map_err(storage)?
            .ok_or(AppError::NotFound)?;
        Ok(ClipAccess { clip, size })
    }

    /// A slice of a clip's file; call [`Self::clip`] first for the permission.
    pub async fn read_range(
        &self,
        id: ClipId,
        offset: u64,
        len: usize,
    ) -> Result<Vec<u8>, AppError> {
        let audio = self.audio.as_ref().ok_or(AppError::NotFound)?;
        audio
            .cache()
            .read_range(id, offset, len)
            .await
            .map_err(storage)?
            .ok_or(AppError::NotFound)
    }
}
