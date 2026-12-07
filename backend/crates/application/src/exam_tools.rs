//! The two exam tools of the Tutor, `next_question` and `grade_answer`
//! (`chat.md` §6.3), behind a port owned by the application.
//!
//! `TutorTools` decides whether a call may run (mode, input shape,
//! `one_per_turn`); what the call does with slots, the Grader and the
//! evidence is the implementation's.

use std::sync::Arc;

use async_trait::async_trait;
use domain::{
    AssessmentKind, ChatRepository, Clock, MessageId, Probe, Skill, Slot, SlotId, SlotKind,
    SlotStatus, Topic, TopicId, TopicRepository, TutorMode, TutorSession, TutorSessionId,
    TutorSessionRepository, TutorSessionStatus, UserId, parse_uuid,
};
use serde_json::{Value, json};

use crate::diagnostic::DiagnosticPlacement;
use crate::error::AppError;
use crate::slot_grading::{SlotGrading, is_person_message};
use crate::time_util::now_millis;
use crate::tutor_sessions::TutorSessionService;
use crate::tutor_tools::{ToolAbort, app_abort, storage_abort};

/// Where an exam tool call happens.
#[derive(Debug, Clone)]
pub struct ExamCall {
    pub user: UserId,
    pub topic_id: TopicId,
    /// The session the turn belongs to, as read when the turn started.
    pub session: TutorSession,
    /// The person's message of this turn: the answer `grade_answer` grades.
    pub answer: Option<MessageId>,
}

/// Input of `grade_answer`, already validated against `tools.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GradeAnswerInput {
    pub slot_id: String,
    pub question_text: String,
}

/// A refusal the model reads; the text is `tool_results.json` `common`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExamRefusal {
    SlotNotOpen,
    NotNextStep,
    SkillsNotConfirmed,
    InternalError,
}

impl ExamRefusal {
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::SlotNotOpen => "slot_not_open",
            Self::NotNextStep => "not_next_step",
            Self::SkillsNotConfirmed => "skills_not_confirmed",
            Self::InternalError => "internal_error",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExamOutcome {
    /// The JSON result of the contract (`chat.md` §6.3).
    Done(Value),
    Refused(ExamRefusal),
}

/// A storage failure or a deleted topic ends the turn, as for the other tools.
pub type ExamResult = Result<ExamOutcome, ToolAbort>;

#[async_trait]
pub trait ExamTools: Send + Sync {
    async fn next_question(&self, call: &ExamCall) -> ExamResult;

    async fn grade_answer(&self, call: &ExamCall, input: GradeAnswerInput) -> ExamResult;
}

/// Placeholder until the slot machinery exists: the model is told, in the
/// generic way, that nothing happened.
pub struct UnavailableExamTools;

#[async_trait]
impl ExamTools for UnavailableExamTools {
    async fn next_question(&self, _call: &ExamCall) -> ExamResult {
        tracing::error!("next_question called but the exam tools are not wired");
        Ok(ExamOutcome::Refused(ExamRefusal::InternalError))
    }

    async fn grade_answer(&self, _call: &ExamCall, _input: GradeAnswerInput) -> ExamResult {
        tracing::error!("grade_answer called but the exam tools are not wired");
        Ok(ExamOutcome::Refused(ExamRefusal::InternalError))
    }
}

/// The exam tools over the slots of the session (`chat.md` §6.3-§6.5).
///
/// It serves the `surprise`, `diagnostic` and `assessment` sessions. The
/// assessment slots (`branch`, `final_skill`, `integrated`) are made lazily,
/// one per `next_question`, along the plan fixed at the start of the session.
pub struct SessionExamTools {
    sessions: Arc<dyn TutorSessionRepository>,
    topics: Arc<dyn TopicRepository>,
    chats: Arc<dyn ChatRepository>,
    grading: Arc<SlotGrading>,
    diagnostic: Arc<DiagnosticPlacement>,
    service: Arc<TutorSessionService>,
    clock: Arc<dyn Clock>,
}

/// The session as it is now, with its topic.
struct Loaded {
    topic: Topic,
    session: TutorSession,
}

impl SessionExamTools {
    #[must_use]
    pub fn new(
        sessions: Arc<dyn TutorSessionRepository>,
        topics: Arc<dyn TopicRepository>,
        chats: Arc<dyn ChatRepository>,
        grading: Arc<SlotGrading>,
        diagnostic: Arc<DiagnosticPlacement>,
        service: Arc<TutorSessionService>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            sessions,
            topics,
            chats,
            grading,
            diagnostic,
            service,
            clock,
        }
    }

    /// Reads the topic and the session again: `ExamCall.session` is the
    /// snapshot of the start of the turn. `None` when the session closed since.
    async fn load(&self, call: &ExamCall) -> Result<Option<Loaded>, ToolAbort> {
        let topic = self
            .topics
            .get(call.user, call.topic_id)
            .await
            .map_err(|e| storage_abort(&e))?
            .ok_or(ToolAbort::Gone)?;
        let session = self
            .sessions
            .get_session(call.user, call.session.id)
            .await
            .map_err(|e| storage_abort(&e))?
            .filter(TutorSession::is_open);
        Ok(session.map(|session| Loaded { topic, session }))
    }

    /// The session as it is now, whatever its status. A recheck session is
    /// finished by the grading itself, so the replay of that very grading
    /// finds it closed.
    async fn load_any(&self, call: &ExamCall) -> Result<Loaded, ToolAbort> {
        let topic = self
            .topics
            .get(call.user, call.topic_id)
            .await
            .map_err(|e| storage_abort(&e))?
            .ok_or(ToolAbort::Gone)?;
        let session = self
            .sessions
            .get_session(call.user, call.session.id)
            .await
            .map_err(|e| storage_abort(&e))?
            .ok_or(ToolAbort::Gone)?;
        Ok(Loaded { topic, session })
    }

    fn not_served(loaded: &Loaded) -> Option<ExamOutcome> {
        (!matches!(
            loaded.session.mode,
            TutorMode::Surprise | TutorMode::Diagnostic | TutorMode::Assessment
        ))
        .then(|| {
            tracing::error!(mode = %loaded.session.mode, "an exam tool of a mode that has no slots");
            ExamOutcome::Refused(ExamRefusal::InternalError)
        })
    }
}

/// The wire name of a probe, as the Tutor reads it (`standard`, `edge_case`, `teach_back`).
const fn probe_name(probe: Probe) -> &'static str {
    match probe {
        Probe::Standard => "standard",
        Probe::EdgeCase => "edge_case",
        Probe::TeachBack => "teach_back",
    }
}

fn skill_json(slot: &Slot, skill: Option<&Skill>) -> Value {
    let Some(key) = &slot.plan.skill_key else {
        return Value::Null;
    };
    match skill {
        Some(s) => json!({"key": s.key.as_str(), "name": s.name, "description": s.description}),
        // The skill was retired since the slot was made: the key still says what it was.
        None => json!({"key": key.as_str(), "name": key.as_str(), "description": ""}),
    }
}

/// `next_question` once the session has no question left.
fn done_json(summary: &Value) -> Value {
    json!({
        "slot_id": null, "kind": null, "skill": null, "difficulty": null,
        "probe": null, "prepared_text": null, "remaining": 0, "done": true,
        "summary": summary,
    })
}

#[async_trait]
impl ExamTools for SessionExamTools {
    async fn next_question(&self, call: &ExamCall) -> ExamResult {
        let Some(loaded) = self.load(call).await? else {
            return Ok(ExamOutcome::Refused(ExamRefusal::SlotNotOpen));
        };
        if let Some(refusal) = Self::not_served(&loaded) {
            return Ok(refusal);
        }
        // A `preparing` assessment has no slot yet: its job is still running.
        if loaded.session.status == TutorSessionStatus::Preparing {
            return Ok(ExamOutcome::Refused(ExamRefusal::SlotNotOpen));
        }
        let (user, session) = (call.user, loaded.session.id);
        // Retries share one deadline with the rest of the call (§6.5).
        let deadline = self.grading.deadline();
        self.grading
            .retry_pending(user, &loaded.topic, session, call.answer, deadline)
            .await
            .map_err(|e| app_abort(&e))?;

        // A diagnostic makes its slots as the Tutor asks, following the
        // verdicts so far, and an assessment along its plan; a surprise session
        // has its single slot from the start.
        let open = match loaded.session.mode {
            TutorMode::Diagnostic => self
                .diagnostic
                .open_or_next_slot(user, &loaded.topic, &loaded.session)
                .await
                .map_err(|e| app_abort(&e))?,
            TutorMode::Assessment => self
                .service
                .open_or_next_assessment_slot(user, &loaded.session)
                .await
                .map_err(|e| app_abort(&e))?,
            _ => self
                .sessions
                .open_slot(user, session)
                .await
                .map_err(|e| storage_abort(&e))?,
        };
        let Some(mut slot) = open else {
            return self.end_of_session(&loaded).await;
        };
        if slot.asked_at.is_none() {
            if slot.mark_asked(now_millis(self.clock.as_ref())).is_err() {
                return Ok(ExamOutcome::Refused(ExamRefusal::InternalError));
            }
            match self.sessions.update_slot(user, &slot).await {
                Ok(()) => {}
                // Closed by someone else a moment ago.
                Err(domain::RepositoryError::Conflict) => {
                    return Ok(ExamOutcome::Refused(ExamRefusal::SlotNotOpen));
                }
                Err(e) => return Err(storage_abort(&e)),
            }
        }
        let skill = match &slot.plan.skill_key {
            Some(key) => self
                .grading
                .skill(user, loaded.topic.id, key)
                .await
                .map_err(|e| app_abort(&e))?,
            None => None,
        };
        // Questions after this one: a surprise session has the one question; an
        // assessment has the planned slots not made yet (§6.3).
        let remaining = match loaded.session.mode {
            TutorMode::Diagnostic => self
                .diagnostic
                .questions_left(user, &loaded.topic, &loaded.session)
                .await
                .map_err(|e| app_abort(&e))?,
            TutorMode::Assessment => {
                let made = self
                    .sessions
                    .slots(user, session)
                    .await
                    .map_err(|e| storage_abort(&e))?
                    .len();
                loaded.session.planned_slots().saturating_sub(made)
            }
            _ => 0,
        };
        Ok(ExamOutcome::Done(json!({
            "slot_id": slot.id.to_string(),
            "kind": slot.plan.kind.as_str(),
            "skill": skill_json(&slot, skill.as_ref()),
            "difficulty": slot.plan.difficulty.map(domain::Difficulty::as_str),
            "probe": probe_name(slot.plan.probe),
            "prepared_text": slot.plan.prepared_text,
            "remaining": remaining,
            "done": false,
        })))
    }

    async fn grade_answer(&self, call: &ExamCall, input: GradeAnswerInput) -> ExamResult {
        let loaded = self.load_any(call).await?;
        if let Some(refusal) = Self::not_served(&loaded) {
            return Ok(refusal);
        }
        let (user, session) = (call.user, loaded.session.id);
        let wanted = parse_uuid(input.slot_id.trim());
        // A retried turn: this answer already settled the slot. The stored
        // verdict comes back, with no new grading and no new evidence (a
        // slot whose evidence a crash lost gets it now).
        if let Some(answer) = call.answer {
            let slots = self
                .sessions
                .slots(user, session)
                .await
                .map_err(|e| storage_abort(&e))?;
            let replayed = slots
                .into_iter()
                .find(|s| Some(s.id.as_uuid()) == wanted && s.answer_message_id == Some(answer));
            if let Some(slot) = replayed {
                return self.replay(&loaded, slot).await;
            }
        }
        if !loaded.session.is_open() {
            return Ok(ExamOutcome::Refused(ExamRefusal::SlotNotOpen));
        }
        let deadline = self.grading.deadline();
        let open = self
            .sessions
            .open_slot(user, session)
            .await
            .map_err(|e| storage_abort(&e))?;
        let Some(slot) = open.filter(|s| Some(s.id.as_uuid()) == wanted) else {
            return Ok(ExamOutcome::Refused(ExamRefusal::SlotNotOpen));
        };
        // The slot is of the kind its session makes; anything else is a defect.
        let kind_fits = match (slot.plan.kind, loaded.session.mode) {
            (SlotKind::Surprise, TutorMode::Surprise)
            | (SlotKind::Diagnostic, TutorMode::Diagnostic) => true,
            (kind, TutorMode::Assessment) => matches!(
                (kind, loaded.session.assessment_kind),
                (SlotKind::Branch, Some(AssessmentKind::Branch))
                    | (
                        SlotKind::FinalSkill | SlotKind::Integrated,
                        Some(AssessmentKind::Final)
                    )
            ),
            _ => false,
        };
        if !kind_fits {
            return Ok(ExamOutcome::Refused(ExamRefusal::InternalError));
        }
        let Some(answer_id) = call.answer else {
            tracing::error!("grade_answer without a message of the person");
            return Ok(ExamOutcome::Refused(ExamRefusal::InternalError));
        };
        let answer = self
            .chats
            .get(call.topic_id, answer_id)
            .await
            .map_err(|e| storage_abort(&e))?
            .filter(is_person_message);
        let Some(answer) = answer else {
            tracing::error!("the answer to grade is not a message of the person");
            return Ok(ExamOutcome::Refused(ExamRefusal::InternalError));
        };
        // The question counts only if it was handed out before this answer: a
        // retried turn or a `next_question` of the same turn leaves the
        // person's message as what it is, not an answer (the same rule the
        // Tutor's context follows).
        if slot.asked_at.is_none_or(|at| at >= answer.created_at) {
            return Ok(ExamOutcome::Refused(ExamRefusal::SlotNotOpen));
        }
        // The input check of the tool already refuses a blank text; this
        // only keeps the grading from running on one if that ever changes.
        let question = input.question_text.trim();
        if question.is_empty() {
            tracing::error!("grade_answer reached the exam tools with a blank question");
            return Ok(ExamOutcome::Refused(ExamRefusal::InternalError));
        }
        let settled = self
            .grading
            .grade_slot(user, &loaded.topic, slot, question, &answer, deadline)
            .await
            .map_err(|e| app_abort(&e))?;
        // The answer of this turn is graded first: it is what the Tutor is
        // waiting for, and a slow Grader must not spend the 20 s on older
        // slots and leave it pending. Those get what is left of the deadline
        // (§6.5); a call that refuses retries nothing, `next_question` does.
        self.grading
            .retry_pending(user, &loaded.topic, session, call.answer, deadline)
            .await
            .map_err(|e| app_abort(&e))?;
        Ok(Self::slot_result(&settled.slot))
    }
}

impl SessionExamTools {
    /// The session has no question left: it ends here (`next_question` with
    /// `done: true`).
    async fn end_of_session(&self, loaded: &Loaded) -> ExamResult {
        let (user, session) = (loaded.topic.user_id, loaded.session.id);
        if loaded.session.mode == TutorMode::Diagnostic {
            // Placement first, the session last: a crash in between is re-run by
            // the next `next_question`, and a skill already placed stays as it is.
            let completed = self
                .diagnostic
                .complete(user, &loaded.topic, &loaded.session)
                .await
                .map_err(|e| app_abort(&e))?;
            self.service
                .finish_with(user, session, completed.result)
                .await
                .map_err(|e| app_abort(&e))?;
            // A slot graded after the read the result comes from, but before
            // the session finished, found no finished session to place on (its
            // own `settle_late` was a no-op): place it now.
            self.settle_graded_since(user, &loaded.topic, session, &completed.pending_slots)
                .await
                .map_err(|e| app_abort(&e))?;
            return Ok(ExamOutcome::Done(done_json(&completed.summary)));
        }
        if loaded.session.mode == TutorMode::Assessment {
            // The plan is exhausted and no slot is open: the result is decided
            // here (`chat.md` §6.1). A retry finds the session finished.
            self.service
                .finish_assessment(user, session)
                .await
                .map_err(|e| app_abort(&e))?;
        } else {
            // A recheck session whose slot closed without the session finishing
            // (a crash between the two writes) finishes here.
            self.service
                .settle_recheck(user, session, None)
                .await
                .map_err(|e| app_abort(&e))?;
        }
        let slots = self
            .sessions
            .slots(user, session)
            .await
            .map_err(|e| storage_abort(&e))?;
        let count = |status| slots.iter().filter(|s| s.status == status).count();
        let mut summary = json!({
            "graded": count(SlotStatus::Graded),
            "pending": count(SlotStatus::Pending),
        });
        if loaded.session.mode == TutorMode::Assessment {
            // The result is the one `finish_assessment` stored (`chat.md` §6.3),
            // so the Tutor and the app tell the same story. The failed skills
            // come from the same slots, in plan order.
            let stored = self
                .sessions
                .get_session(user, session)
                .await
                .map_err(|e| storage_abort(&e))?;
            // As stored: false as soon as a slot failed, even with others
            // still pending; null only while nothing failed and some are pending.
            let passed = stored.and_then(|s| s.result).and_then(|r| r.passed);
            let to_review: Vec<String> = if passed == Some(true) {
                Vec::new()
            } else {
                domain::chat_assessment_outcome(&slots)
                    .result
                    .failed_skill_keys
                    .iter()
                    .map(|k| k.as_str().to_owned())
                    .collect()
            };
            summary["passed"] = json!(passed);
            summary["skills_to_review"] = json!(to_review);
        }
        Ok(ExamOutcome::Done(done_json(&summary)))
    }

    /// The slots that were `pending` when the result was computed and are
    /// `graded` now get their late placement.
    async fn settle_graded_since(
        &self,
        user: UserId,
        topic: &Topic,
        session: TutorSessionId,
        was_pending: &[SlotId],
    ) -> Result<(), AppError> {
        if was_pending.is_empty() {
            return Ok(());
        }
        for slot in self.sessions.slots(user, session).await? {
            if slot.status == SlotStatus::Graded && was_pending.contains(&slot.id) {
                // Its evidence may not have been written yet by the grading
                // that stored the verdict: the placement needs it.
                self.grading.ensure_evidence(user, topic, &slot).await?;
                self.diagnostic.settle_late(user, topic, &slot).await?;
            }
        }
        Ok(())
    }

    /// The answer of `grade_answer` for a slot as stored. A surprise check
    /// shows its result: it is the point of the check. A diagnostic does not:
    /// `reveal` is false and the feedback stays hidden, so the diagnosis does
    /// not turn into a lesson (`chat.md` §6.3). A `void` slot (the
    /// session ended while it was graded) is a refusal, never `pending`: no
    /// retry will ever grade it.
    fn slot_result(slot: &Slot) -> ExamOutcome {
        let verdict = match (slot.status, slot.verdict) {
            (SlotStatus::Graded, Some(v)) => v.as_str(),
            (SlotStatus::Pending, _) => "pending",
            _ => return ExamOutcome::Refused(ExamRefusal::SlotNotOpen),
        };
        let reveal = slot.plan.kind != SlotKind::Diagnostic;
        let graded = slot.status == SlotStatus::Graded;
        ExamOutcome::Done(json!({
            "verdict": verdict,
            "reveal": reveal,
            "follow_up_allowed": false,
            "feedback": slot.feedback.clone().filter(|_| graded && reveal),
        }))
    }

    /// `grade_answer` on the slot this turn's answer already settled.
    async fn replay(&self, loaded: &Loaded, slot: Slot) -> ExamResult {
        if slot.status == SlotStatus::Graded {
            let change = self
                .grading
                .ensure_evidence(loaded.topic.user_id, &loaded.topic, &slot)
                .await
                .map_err(|e| app_abort(&e))?;
            // A crash after the verdict also left the recheck session open, or
            // closed without the change this evidence makes (idempotent).
            self.service
                .settle_recheck(loaded.topic.user_id, slot.session_id, change)
                .await
                .map_err(|e| app_abort(&e))?;
            self.service
                .settle_assessment(loaded.topic.user_id, slot.session_id)
                .await
                .map_err(|e| app_abort(&e))?;
        }
        Ok(Self::slot_result(&slot))
    }
}
