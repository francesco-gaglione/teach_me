//! Ports: traits implemented by the infrastructure layer.

mod audio;
mod call_conversations;
mod call_repository;
mod call_tokens;
mod clock;
mod crypto;
mod events;
mod id_generator;
pub mod llm;
mod parameter_optimizer;
mod repository;
mod review_scheduler;
mod skill_repository;
mod stt;
mod tutor_session_repository;

pub use audio::{AudioQueue, ClipRepository, ClipStore, SpeechSynthesizer, StoredFile, TtsUsage};
pub use call_conversations::{CallConversationError, CallConversations, ConversationDuration};
pub use call_repository::CallRepository;
pub use call_tokens::{CallTokenError, CallTokens, IssuedToken};
pub use clock::Clock;
pub use crypto::{CryptoError, PasswordHasher, SecretCipher, TokenIssuer};
pub use events::TopicEventPublisher;
pub use id_generator::IdGenerator;
pub use parameter_optimizer::{OptimizerError, ParameterOptimizer};
pub use repository::{
    AttemptRepository, ChatRepository, DocumentRepository, FolderRepository, HighlightRepository,
    JobRepository, LearningRepository, LessonRepository, LlmUsageRepository, MissionRepository,
    PreferenceRepository, RepositoryError, ResourceRepository, ReviewMigrationRepository,
    ReviewOptimizationRepository, ReviewRepository, SessionRepository, StrokeRepository,
    TopicRepository, UserRepository,
};
pub use review_scheduler::{ReviewScheduler, SchedulerError};
pub use skill_repository::{
    AttemptEvidence, EvidenceRepository, RecordSkill, SkillBasis, SkillRepository,
};
pub use stt::SpeechTranscriber;
pub use tutor_session_repository::TutorSessionRepository;
