//! Application layer: use cases orchestrating domain ports.

pub mod assessment_preparation;
pub mod attempts;
pub mod audio;
pub mod audio_cleanup;
pub mod audio_queue;
pub mod audio_service;
pub mod budget;
pub mod call_lesson;
mod call_live;
pub mod call_prompts;
pub mod call_session;
pub mod calls;
pub mod chat;
pub mod completion;
pub mod component_requests;
pub mod context;
pub mod diagnosis_history;
pub mod diagnostic;
pub mod dictation;
pub mod document_context;
pub mod documents;
pub mod error;
pub mod exam_tools;
pub mod folders;
pub mod generation;
pub mod grader;
pub mod highlights;
pub mod jobs;
pub mod lesson_context;
pub mod lesson_plan;
pub mod lessons;
pub mod llm_keys;
pub mod mission;
pub mod next_step;
pub mod next_step_start;
pub mod paging;
pub mod plan_skills;
pub mod planned_visual;
pub mod preferences;
pub mod prompts;
pub mod research;
pub mod research_output;
pub mod retry;
pub mod review_migration;
pub mod review_optimization;
pub mod reviews;
pub mod skill_backfill;
pub mod skill_decomposition;
pub mod skill_evidence;
pub mod skill_job;
mod skill_version;
pub mod skills;
pub mod slot_grading;
pub mod socratic_input;
pub mod strokes;
pub mod structured;
pub mod surprise;
pub mod topics;
pub mod tutor_grading;
pub mod tutor_mode;
pub mod tutor_sessions;
pub mod tutor_tools;
pub mod users;
pub mod web_fetch;

mod time_util;

#[cfg(test)]
mod assessment_chat_tests;
#[cfg(test)]
mod assessment_preparation_tests;
#[cfg(test)]
mod call_lesson_tests;
#[cfg(test)]
mod calls_tests;
#[cfg(test)]
mod chat_tests;
#[cfg(test)]
mod diagnostic_tests;
#[cfg(test)]
pub(crate) mod document_tests;
#[cfg(test)]
mod exam_tools_tests;
#[cfg(test)]
mod fakes;
#[cfg(test)]
mod jobs_tests;
#[cfg(test)]
mod lesson_request_tests;
#[cfg(test)]
mod lesson_tests;
#[cfg(test)]
mod llm_tests;
#[cfg(test)]
mod mission_tests;
#[cfg(test)]
mod next_step_tests;
#[cfg(test)]
mod research_tests;
#[cfg(test)]
mod retry_tests;
#[cfg(test)]
mod review_optimization_tests;
#[cfg(test)]
mod review_tests;
#[cfg(test)]
mod skill_backfill_tests;
#[cfg(test)]
mod skill_decomposition_tests;
#[cfg(test)]
mod skills_tests;
#[cfg(test)]
mod surprise_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tutor_grading_tests;
#[cfg(test)]
mod tutor_mode_tests;
#[cfg(test)]
mod tutor_session_tests;
#[cfg(test)]
mod users_tests;

pub use assessment_preparation::{
    AssessmentPreparer, PreparationError, PreparationInput, RunAssessmentPreparation,
};
pub use attempts::AttemptService;
pub use audio::{
    AudioError, CleanupReport, ClipCache, ENGINE_ELEVENLABS, ENGINE_LOCAL, EngineSummary,
    ExternalEngine,
};
pub use audio_cleanup::AudioCleaner;
pub use audio_queue::{AudioPreparer, AudioSettings, AudioWorker, Step as AudioStep};
pub use audio_service::{
    AudioService, ClipAccess, Manifest, ManifestBlock, ManifestClip, ManifestStatus, VoiceEntry,
    VoiceList,
};
pub use budget::LlmBudget;
pub use call_live::{CallCloseCause, CallClosed};
pub use call_prompts::{CallPrompt, CallPrompts};
pub use call_session::{
    CallClosure, CallEndReason, CallInput, CallOutput, CallPorts, CallSession, CallSessionError,
    CallSetup, CallState, MAX_UTTERANCE_BYTES,
};
pub use calls::{CallAvailability, CallEnded, CallService, CallStarted, MAX_CALL_SECONDS};
pub use chat::{ChatService, ChatSettings, MessagePage, SentTurn};
pub use completion::RunLessonCompletion;
pub use component_requests::ComponentRequestService;
pub use diagnosis_history::DiagnosisHistory;
pub use diagnostic::{Completed, DiagnosticPlacement};
pub use dictation::{
    Dictated, DictationAvailability, DictationError, DictationService, SttEngines, is_language_code,
};
pub use document_context::DocumentSource;
pub use documents::{DocumentService, ImportDocument, NewUpload};
pub use error::{AppError, ConflictReason};
pub use exam_tools::{
    ExamCall, ExamOutcome, ExamRefusal, ExamResult, ExamTools, GradeAnswerInput, SessionExamTools,
    UnavailableExamTools,
};
pub use folders::FolderService;
pub use generation::{GenerateLesson, LessonSettings};
pub use grader::{EarlierAttempt, Grader, GraderMode, GraderOutput, QuestionToGrade};
pub use highlights::HighlightService;
pub use jobs::{
    Heartbeat, JobContext, JobFailure, JobHandler, JobRunner, JobService, JobSettings, JobSweep,
    RUNNER_HEARTBEAT, Recovery,
};
pub use lesson_plan::{
    MAX_PLAN_PAGES, PlanDocument, PlanFacts, PlanSection, ValidPlan, validate_plan,
};
pub use lessons::{CompletionView, InProgressItem, LessonItem, LessonService, LessonView};
pub use llm_keys::{KeyError, KeyScopedLlm, LlmKeys, key_context, with_key};
pub use mission::MissionService;
pub use next_step::{ComputedStep, NextStepService};
pub use next_step_start::{StartOutcome, StepStarter};
pub use paging::{DEFAULT_PAGE_SIZE, MAX_PAGE_SIZE, clamp_limit};
pub use plan_skills::{active_skill_keys, skills_section as planner_skills_section};
pub use preferences::PreferenceService;
pub use prompts::{
    LessonPrompts, ResearcherPrompts, RolePrompts, TeacherPrompts, TutorModePrompts, TutorPrompts,
};
pub use research::{ResearchSettings, ResourceService, ResourcesView, RunResearch};
pub use retry::{RetryPolicy, RetryingLlm, SystemRetryEnv};
pub use review_migration::{MigrateReviewModel, MigrationReport};
pub use review_optimization::{OptimizationSchedule, OptimizeReviewParameters, UserRun};
pub use reviews::{DueReviews, ReviewService, ReviewView, SuspendedReviews, Vote};
pub use skill_backfill::RunSkillBackfill;
pub use skill_decomposition::{
    CurrentSkills, Decomposition, DecompositionError, DecompositionInput, ExistingTopic,
    RecordAssignment, SkillDecomposer, VAGUE_NAME_VERBS, normalise_skill_name,
};
pub use skill_evidence::{EvidenceOrigin, NewEvidence, RECHECK_AFTER, SkillEvidence};
pub use skill_job::{DecompositionCatchUp, RunSkillDecomposition};
pub use skills::{
    BranchView, FIRST_VERSION, FinalAssessmentStatus, MapStatus, SkillMapView, SkillService,
    SkillView,
};
pub use slot_grading::{BudgetGate, Settled, SlotGrading};
pub use socratic_input::{LessonKindError, LessonKindInput, SocraticInput, SurpriseCheck};
pub use strokes::StrokeService;
pub use surprise::{SurpriseChecks, SurpriseChoice, SurpriseOutcome, SurpriseSession};
pub use topics::{RawLevel, TopicService, UpdateTopic};
pub use tutor_grading::{RunTutorGrading, TutorGradingSettings, TutorGradingSweep};
pub use tutor_mode::{
    ModeSections, SessionTurn, append_mode_sections, effective_mode, mode_allows,
    render_pending_slot, render_skill_map,
};
pub use tutor_sessions::{
    OpenedSession, TutorSessionService, branch_assessment_plan, final_assessment_plan,
    is_exam_session, surprise_rubric,
};
pub use users::{
    AccountService, AuthService, Authenticated, CreateUser, CreatedUser, LoggedIn, LoginLimiter,
    NewAccount, PasswordSet, UserAdmin,
};
