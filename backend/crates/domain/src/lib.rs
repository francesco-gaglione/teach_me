//! Domain layer: entities, rules and ports. No framework dependencies.

pub mod assessing;
pub mod audio;
pub mod backfill;
pub mod call;
pub mod chat;
pub mod completion;
pub mod demotion;
pub mod document;
pub mod error;
pub mod event;
pub mod evidence;
pub mod folder;
pub mod ids;
pub mod job;
pub mod language;
pub mod learning;
pub mod lesson;
pub mod mission;
pub mod next_step;
pub mod pagination;
pub mod placement;
pub mod ports;
pub mod preference;
pub mod resource;
pub mod secret;
pub mod skill;
pub mod stt;
pub mod surprise;
pub mod topic;
pub mod tutor_session;
pub mod user;
pub mod validation;

pub use assessing::{
    ChatAssessmentOutcome, apply_placement, assessment_outcome, chat_assessment_outcome,
    failed_assessments, failed_chat_assessments, final_assessment_passed,
    final_chat_assessment_passed, lesson_placement, outcome_passed,
};
pub use audio::{
    AudioRequest, BlockAudioState, CLIP_MAX_IDLE, Clip, EngineInfo, GRANT_REFRESH, QueuedAudio,
    SpeechError, SynthesizedClip, Voice, clip_key, text_hash, usage_month,
};
pub use backfill::{AGAIN_WINDOW, RecordHistory, RecordReviewHistory, backfill_estimate};
pub use call::{Call, minutes_from_seconds};
pub use chat::{
    ChatCursor, ChatErrorCode, ChatMessage, ChatRuleError, MessageError, MessagePart, MessageRole,
    MessageStatus, MessageText, has_active_turn,
};
pub use completion::{
    ASSESSMENT_COOLDOWN, AssessmentRetry, CompletionTrigger, RECHECK_THRESHOLD, TopicCompletion,
    UnknownTopicCompletion, all_at_target, assessment_retry, completion_after_target_change,
    next_completion, skills_below_target,
};
pub use demotion::{DEMOTION_WINDOW, Demotion, demote};
pub use document::{
    Document, DocumentFiles, DocumentSection, DocumentStatus, DocumentView, ExtractedPdf,
    ImportedDocument, OutlineEntry, PdfError, PdfTextExtractor,
};
pub use error::DomainError;
pub use event::{TopicEvent, TopicEventPayload};
pub use evidence::{
    CLOSED_OR_GUIDED_CAP, Evidence, EvidenceRecord, EvidenceResult, EvidenceSource,
    EvidenceVerdict, ExerciseClass, INDEPENDENCE_GAP, Probe, Promotion, Recall, SessionKind,
    SessionRef, promote, recall_for, result_for,
};
pub use folder::{Folder, FolderCursor, FolderName, FolderSummary, NewFolder};
pub use ids::{
    AttemptId, CallId, ClipId, ComponentRequestId, DocumentId, EvidenceId, FolderId,
    GlossaryTermId, JobId, LearningRecordId, LessonId, MessageId, PreferenceId, ResourceId,
    ReviewCardId, ReviewLogId, SessionId, SlotId, TopicId, TutorSessionId, UserId, parse_uuid,
};
pub use job::{
    Job, JobCursor, JobError, JobErrorCode, JobKind, JobProgress, JobResult, JobRuleError,
    JobStatus, LessonSpec, LessonSpecError, UnknownJobValue,
};
pub use language::{ContentLanguage, UnknownContentLanguage};
pub use learning::{
    Answer, AssessmentLesson, AssessmentResult, AssessmentStatus, Attempt, AttemptRuleError,
    COMPONENT_REQUEST_EXAMPLES, CardDraft, CardKind, CardOrigin, CardSchedule, CardStatus,
    CardTarget, CardVotes, CompletionSave, CompletionSummary, ComponentRequest,
    ComponentRequestCursor, ComponentRequestDraft, ComponentRequestExample, ComponentRequestGroup,
    DueCursor, DueStats, DueTopic, Exercise, ExerciseKind, FEEDBACK_MAX_CHARS, FIRST_REVIEW_DELAY,
    FollowUp, GeneratedLesson, GlossaryTerm, Grade, InProgressCursor, InProgressLesson,
    LearningRecord, Lesson, LessonCursor, LessonExercises, LessonKind, LessonMeta, LessonOutputs,
    LessonQualityWarning, LessonStatus, MISCONCEPTION_MAX_CHARS, MemoryBasis, MemoryValues,
    NewCard, NewRecord, OptimizationAttempt, OptimizationOutcome, Outcome, Rating, RatingIntervals,
    RecordCursor, RecordDraft, RecordKind, RecordStatus, RecorderContext, RecorderDraft,
    ReviewCard, ReviewEvent, ReviewItem, ReviewLog, ReviewSample, ReviewState, SECONDS_PER_CARD,
    SOCRATIC_MAX_ATTEMPTS, SchedulerParameters, StoredLesson, SuspendedCursor, Suspension,
    SuspensionReason, TermCursor, TermDraft, TermUpsert, UNDO_WINDOW, UnknownLearningValue,
    UserWeights, Verdict, VoteRecord, component_request_drafts, derive_flashcard_outcome,
    estimated_minutes, has_passed_attempt, is_to_consolidate, term_sort_key,
    validate_record_skills, validate_recorder,
};
pub use lesson::{
    BLOCK_TYPES, Highlight, HighlightColor, HighlightDraft, HighlightIssue, HighlightTargets,
    LessonDocument, LessonErrorCode, LessonIssue, LessonValidator, MAX_HIGHLIGHTS,
    MAX_LESSON_MINUTES, MAX_POINTS_PER_STROKE, MAX_POINTS_TOTAL, MAX_STROKES, MIN_LESSON_MINUTES,
    QualityWarning, ReadableBlock, SocraticBranch, SocraticContext, SocraticLessonKind, Stroke,
    StrokeColor, StrokeDraft, StrokeIssue, StrokeTargets, StrokeWidth, ValidationContext,
    ValidatorConfig, client_view, diagnostic_single_question_from, document_minutes,
    force_required_questions, lesson_minutes, readable_blocks, set_computed_minutes, warning_score,
};
pub use mission::{
    Mission, MissionContent, MissionCursor, MissionRuleError, MissionStatus, TopicMission,
    UnknownMissionStatus,
};
pub use next_step::{
    ActionRefusal, AssessmentScope, FailedAssessment, FinalAvailability, NextStep, NextStepInput,
    NextStepKind, NextStepReason, NoActiveSkills, OpenLesson, RequestedAction, check_action,
    final_availability, next_step,
};
pub use pagination::{Page, PageRequest};
pub use placement::{
    DIAGNOSTIC_PROBE, Placement, next_question as next_diagnostic_question, placed_levels,
    placement as diagnostic_placement, questions_left as diagnostic_questions_left,
};
pub use ports::llm;
pub use ports::{
    AttemptEvidence, AttemptRepository, AudioEncoding, AudioQueue, AudioStream, CallRepository,
    ChatRepository, Chunks, ClipRepository, ClipStore, Clock, CryptoError, DocumentRepository,
    EvidenceRepository, FolderRepository, HighlightRepository, IdGenerator, JobRepository,
    LearningRepository, LessonRepository, LlmUsageRepository, MissionRepository, OneChunk,
    OptimizerError, ParameterOptimizer, PasswordHasher, PreferenceRepository, RecordSkill,
    RepositoryError, ResourceRepository, ReviewMigrationRepository, ReviewOptimizationRepository,
    ReviewRepository, ReviewScheduler, SchedulerError, SecretCipher, SessionRepository, SkillBasis,
    SkillJobStart, SkillRepository, SpeechStream, SpeechSynthesizer, SpeechTranscriber, StoredFile,
    StrokeRepository, TokenIssuer, TopicEventPublisher, TopicRepository, TranscriptEvent,
    TranscriptStream, TtsUsage, TutorSessionRepository, UserRepository, collect_finals, join_text,
};
pub use preference::{Preference, PreferenceCursor, PreferenceScope, PreferenceText, ScopeKind};
pub use resource::{
    Gap, ResearchInfo, ResearchOutcome, Resource, ResourceDraft, ResourceKind, SourceType,
    TopicResources, https_host, normalize_url,
};
pub use secret::Secret;
pub use skill::{
    BranchDraft, BranchStatus, Skill, SkillBranch, SkillDraft, SkillKey, SkillLevel, SkillStatus,
    SkillStructure, SkillTree, TargetLevel, weakest_per_branch,
};
pub use stt::{MAX_DICTATION_SECONDS, SttEngineId, TranscribeError, Transcription};
pub use surprise::{SURPRISE_GAP, chat_surprise_due, surprise_candidate, surprise_probe};
pub use topic::{
    CheckVia, SkillsStamps, SkillsState, StateChange, Topic, TopicCursor, TopicMode,
    TopicRuleError, TopicState, TopicTitle, UnknownCheckVia, UnknownSkillsState, UnknownTopicMode,
};
pub use tutor_session::{
    AssessmentKind, Difficulty, IntegratedProblem, LevelChange, OpenedFrom, RUBRIC_MAX_CHARS,
    RUBRIC_POINT_MAX_CHARS, RUBRIC_POINTS_MAX, RUBRIC_POINTS_MIN, SESSION_IDLE_LIMIT,
    SessionResult, Slot, SlotKind, SlotPlan, SlotStatus, SlotVerdict, TutorMode, TutorRuleError,
    TutorSession, TutorSessionStatus, UnknownTutorValue,
};
pub use user::{
    DisplayName, NewUser, Password, SealedSecret, Session, StoredPasswordHash, TokenDigest, User,
    UserCredentials, Username, parse_api_key,
};
pub use validation::{IssueKind, ValidationIssue};
