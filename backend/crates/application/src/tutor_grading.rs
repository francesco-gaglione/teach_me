//! The `tutor_grading` job (`docs/contracts/chat.md` §6.5, `jobs.md` §1): grades
//! the chat answers a closed Tutor session left `pending`, and gives up on
//! the ones the Grader never answers (`void`).
//!
//! One job per topic, because the queue holds one active job per (topic,
//! kind): it visits every closed session of the topic that has work, and looks
//! again before it ends, since a session may close while it runs and its own
//! request to queue the job found this one active.
//!
//! The grading itself is [`SlotGrading::retry_pending`], the function the chat
//! turns use, so the evidence and the late hooks (`settle_recheck`,
//! `settle_late`) are the same ones.
//!
//! A failed job is not run again on its own (`jobs.md` §1). So the real
//! attempts happen inside one run, spaced by a delay, and a missing key or an
//! exhausted budget ends the run with the matching error code, leaving the
//! slots `pending` and the attempt uncounted: the owner retries the job.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use domain::{
    Clock, JobErrorCode, JobKind, JobProgress, JobResult, JobStatus, RepositoryError, Slot,
    SlotKind, SlotStatus, Topic, TopicRepository, TutorSession, TutorSessionId,
    TutorSessionRepository, TutorSessionStatus, UserId,
};
use time::Duration as Span;
use tokio::time::Instant;

use crate::diagnostic::DiagnosticPlacement;
use crate::error::AppError;
use crate::jobs::{JobContext, JobFailure, JobHandler, JobService, JobSweep};
use crate::llm_keys::{KeyError, LlmKeys};
use crate::slot_grading::{BudgetGate, SlotGrading};
use crate::time_util::now_millis;
use crate::tutor_sessions::TutorSessionService;

/// How far before the start of a run the graded slots of a closed session are
/// visited just to repair their evidence and late hooks (a crash between the
/// verdict and what follows it). Pending slots are visited whenever they were
/// left.
const EVIDENCE_REPAIR_WINDOW: Span = Span::days(1);

/// Times the job looks again for sessions that closed while it ran.
const MAX_SCANS: u32 = 5;

/// Knobs of the job.
#[derive(Debug, Clone, Copy)]
pub struct TutorGradingSettings {
    /// Real grading attempts per slot in one run; then the slot becomes
    /// `void`. The contract does not fix the number.
    pub attempts: u32,
    /// Wait between two attempts on the same slot.
    pub retry_delay: Duration,
    /// How long the Grader may take for each slot of an attempt.
    pub grader_timeout: Duration,
}

impl Default for TutorGradingSettings {
    fn default() -> Self {
        Self {
            attempts: 3,
            retry_delay: Duration::from_secs(30),
            grader_timeout: Duration::from_secs(90),
        }
    }
}

/// Handler of `tutor_grading` jobs.
pub struct RunTutorGrading {
    topics: Arc<dyn TopicRepository>,
    sessions: Arc<dyn TutorSessionRepository>,
    grading: Arc<SlotGrading>,
    diagnostic: Arc<DiagnosticPlacement>,
    service: Arc<TutorSessionService>,
    keys: Arc<LlmKeys>,
    clock: Arc<dyn Clock>,
    settings: TutorGradingSettings,
}

impl RunTutorGrading {
    #[must_use]
    #[allow(clippy::too_many_arguments)] // one port per thing the job reads or writes
    pub fn new(
        topics: Arc<dyn TopicRepository>,
        sessions: Arc<dyn TutorSessionRepository>,
        grading: Arc<SlotGrading>,
        diagnostic: Arc<DiagnosticPlacement>,
        service: Arc<TutorSessionService>,
        keys: Arc<LlmKeys>,
        clock: Arc<dyn Clock>,
        settings: TutorGradingSettings,
    ) -> Self {
        Self {
            topics,
            sessions,
            grading,
            diagnostic,
            service,
            keys,
            clock,
            settings,
        }
    }
}

#[async_trait]
impl JobHandler for RunTutorGrading {
    fn needs_llm(&self) -> bool {
        true
    }

    async fn run(&self, ctx: &JobContext) -> Result<JobResult, JobFailure> {
        self.grade(ctx)
            .await
            .map(|()| JobResult::Empty)
            .map_err(JobFailure)
    }
}

/// An error nobody can act on: logged, and the job fails as `internal`.
fn internal(what: &str, e: &dyn std::fmt::Display) -> JobErrorCode {
    tracing::error!(error = %e, "tutor grading: cannot {what}");
    JobErrorCode::Internal
}

impl RunTutorGrading {
    async fn grade(&self, ctx: &JobContext) -> Result<(), JobErrorCode> {
        let job = ctx.job().await;
        let Some(topic) = self
            .topics
            .get_system(job.topic_id)
            .await
            .map_err(|e| internal("read the topic", &e))?
        else {
            tracing::warn!(job = %job.id, "tutor grading: the topic is gone");
            return Err(JobErrorCode::Internal);
        };
        ctx.progress(JobProgress::step("grading")).await;
        // Fixed for the whole run: the scans below look at the same window.
        let since = job
            .started_at
            .unwrap_or_else(|| now_millis(self.clock.as_ref()))
            - EVIDENCE_REPAIR_WINDOW;
        for _ in 0..MAX_SCANS {
            let sessions = self
                .sessions
                .sessions_to_settle(topic.user_id, topic.id, since)
                .await
                .map_err(|e| internal("list the sessions", &e))?;
            let mut graded_any = false;
            for session in sessions {
                graded_any |= self.settle_session(ctx, &topic, &session).await?;
            }
            // Nothing was asked of the Grader: a session that closed meanwhile
            // would have had pending slots, and so work.
            if !graded_any {
                break;
            }
        }
        Ok(())
    }

    /// Settles one closed session: writes the evidence its graded slots lack,
    /// then grades its pending slots one by one, each with its own attempts.
    /// `true` when the Grader was asked about a slot.
    async fn settle_session(
        &self,
        ctx: &JobContext,
        topic: &Topic,
        session: &TutorSession,
    ) -> Result<bool, JobErrorCode> {
        let user = topic.user_id;
        let mut asked = false;
        let slots = self.slots(user, session.id).await?;
        // A crash after a slot was voided, before the hooks ran, leaves the
        // session's `pending_count` still counting it.
        let stale = session.status == TutorSessionStatus::Finished
            && session.result.as_ref().is_none_or(|r| {
                let pending = slots
                    .iter()
                    .filter(|s| s.status == SlotStatus::Pending)
                    .count();
                usize::try_from(r.pending_count).ok() != Some(pending)
            });
        for slot in slots {
            match slot.status {
                SlotStatus::Graded => {
                    self.grading
                        .repair(user, topic, slot)
                        .await
                        .map_err(|e| internal("repair the evidence", &e))?;
                }
                SlotStatus::Void if stale => {
                    self.after_void(user, topic, &slot).await?;
                }
                SlotStatus::Pending
                    if slot.plan.skill_key.is_none() && slot.plan.kind != SlotKind::Integrated =>
                {
                    // Nothing can grade it: only `integrated` has no skill.
                    tracing::warn!(slot = %slot.id, "tutor grading: a pending slot with no skill is left as it is");
                }
                SlotStatus::Pending => {
                    asked |= self.settle_slot(ctx, topic, slot).await?;
                }
                _ => {}
            }
        }
        Ok(asked)
    }

    /// Asks the Grader about a pending slot up to the attempts, each with its
    /// own deadline, and voids it when none of them gave a grade. A slot is
    /// voided as soon as its attempts are spent, so what the run did stays if
    /// the run is cut short. `true` when the Grader was asked.
    async fn settle_slot(
        &self,
        ctx: &JobContext,
        topic: &Topic,
        slot: Slot,
    ) -> Result<bool, JobErrorCode> {
        let user = topic.user_id;
        let mut current = slot;
        let mut asked = false;
        for attempt in 1..=self.settings.attempts {
            self.require_key(user).await?;
            let deadline = Instant::now() + self.settings.grader_timeout;
            let Some(settled) = self
                .grading
                .retry_slot(
                    user,
                    topic,
                    current.clone(),
                    deadline,
                    // The runner checked the budget when the job started; a
                    // job already running is not stopped by it (`jobs.md` §2).
                    BudgetGate::Skip,
                )
                .await
                .map_err(|e| internal("grade a pending slot", &e))?
            else {
                // Its answer is gone or cannot be sent: nothing will ever grade it.
                ctx.progress(JobProgress::step("saving")).await;
                self.void(user, topic, current).await?;
                return Ok(asked);
            };
            // The key, the credit or the budget: no attempt was made. The job
            // ends with the cause and the slot stays pending, for the owner
            // to retry the job.
            if let Some(code) = settled.blocked {
                return Err(code);
            }
            asked = true;
            if settled.slot.status != SlotStatus::Pending {
                return Ok(asked);
            }
            current = settled.slot;
            if attempt < self.settings.attempts {
                tokio::time::sleep(self.settings.retry_delay).await;
            }
        }
        ctx.progress(JobProgress::step("saving")).await;
        self.void(user, topic, current).await?;
        Ok(asked)
    }

    async fn slots(
        &self,
        user: UserId,
        session: TutorSessionId,
    ) -> Result<Vec<Slot>, JobErrorCode> {
        self.sessions
            .slots(user, session)
            .await
            .map_err(|e| internal("read the slots", &e))
    }

    /// The slot yields no evidence (§6.5). The hooks of a late grade follow:
    /// the finished session's `pending_count` is recomputed and
    /// `session_updated` emitted, and a diagnostic skill that was waiting for
    /// the slot is placed on what it has (the medium question alone) or left
    /// as estimated.
    async fn void(&self, user: UserId, topic: &Topic, mut slot: Slot) -> Result<(), JobErrorCode> {
        slot.void().map_err(|e| internal("void a slot", &e))?;
        match self.sessions.update_slot(user, &slot).await {
            Ok(()) => {}
            // Graded (or voided) by someone else meanwhile, who ran the hooks.
            Err(RepositoryError::Conflict | RepositoryError::NotFound) => return Ok(()),
            Err(e) => return Err(internal("store a voided slot", &e)),
        }
        self.after_void(user, topic, &slot).await
    }

    /// The hooks that follow a voided slot. Both are no-ops when there is
    /// nothing to change, so a run that finds a slot voided by a crashed one
    /// runs them again.
    async fn after_void(
        &self,
        user: UserId,
        topic: &Topic,
        slot: &Slot,
    ) -> Result<(), JobErrorCode> {
        let hooks = async {
            self.service
                .settle_recheck(user, slot.session_id, None)
                .await?;
            self.service
                .settle_assessment(user, slot.session_id)
                .await?;
            if slot.plan.kind == SlotKind::Diagnostic {
                self.diagnostic.settle_late(user, topic, slot).await?;
            }
            Ok::<(), AppError>(())
        };
        hooks
            .await
            .map_err(|e| internal("settle a voided slot", &e))
    }

    /// The key of the owner, as the runner checks it at the start: the job ends
    /// with the same code, for the owner to retry. The budget is not looked at
    /// here: it gates the start of a job only (`jobs.md` §2).
    async fn require_key(&self, user: UserId) -> Result<(), JobErrorCode> {
        match self.keys.for_user(user).await {
            Ok(_) => Ok(()),
            Err(KeyError::Missing | KeyError::Unreadable) => Err(JobErrorCode::LlmKeyMissing),
            Err(KeyError::Storage(e)) => Err(internal("read the key", &e)),
        }
    }
}

/// Queues `tutor_grading` for the topics that have a closed session with
/// pending slots and no job on them: the close raced the end of a running job,
/// its enqueue failed, or the backend stopped between the close and the
/// enqueue (`chat.md` §6.5).
pub struct TutorGradingSweep {
    sessions: Arc<dyn TutorSessionRepository>,
    jobs: Arc<JobService>,
}

impl TutorGradingSweep {
    #[must_use]
    pub fn new(sessions: Arc<dyn TutorSessionRepository>, jobs: Arc<JobService>) -> Self {
        Self { sessions, jobs }
    }

    async fn queue(&self, topic: domain::TopicId) {
        // A job that failed is the owner's to retry (`jobs.md` §1): queueing
        // another one at every sweep would fail again at once, with no key,
        // and fill the list. A timeout is the exception: the owner cannot fix
        // it, and the slots it already voided make the next run shorter.
        match self.jobs.latest(topic, JobKind::TutorGrading).await {
            Ok(Some(job))
                if job.status == JobStatus::Failed
                    && job.error.as_ref().map(|e| e.code) != Some(JobErrorCode::Timeout) =>
            {
                return;
            }
            Ok(_) => {}
            Err(e) => {
                tracing::error!(topic_id = %topic, error = %e, "tutor grading sweep: cannot read the latest job");
                return;
            }
        }
        match self
            .jobs
            .enqueue_pending(topic, JobKind::TutorGrading)
            .await
        {
            Ok(Some(job)) => {
                tracing::info!(topic_id = %topic, job = %job.id, "tutor grading sweep: queued a job for stranded slots");
            }
            Ok(None) => {}
            Err(e) => {
                tracing::error!(topic_id = %topic, error = %e, "tutor grading sweep: cannot queue the job");
            }
        }
    }
}

#[async_trait]
impl JobSweep for TutorGradingSweep {
    async fn sweep(&self) {
        let topics = match self.sessions.topics_with_pending_slots().await {
            Ok(topics) => topics,
            Err(e) => {
                tracing::error!(error = %e, "tutor grading sweep: cannot list the topics");
                return;
            }
        };
        for topic in topics {
            self.queue(topic).await;
        }
    }
}
