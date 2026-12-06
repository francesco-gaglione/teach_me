//! Grading of the slots of a Tutor session (`docs/contracts/chat.md` §6.5): the
//! one place that asks the Grader about a chat answer, writes the verdict on
//! the slot and the evidence it implies, and retries what stayed `pending`.
//!
//! The Tutor's `grade_answer` and `next_question` call it inside a turn; the
//! `tutor_grading` job (issue #17, stage 5) calls the same functions with a
//! longer deadline. A caller outside a chat turn must scope the user's key
//! itself (`with_key`): inside a turn it is already scoped.

use std::sync::Arc;
use std::time::Duration;

use domain::chat::MESSAGE_TEXT_MAX_CHARS;
use domain::{
    ChatMessage, ChatRepository, Clock, EvidenceSource, EvidenceVerdict, ExerciseClass,
    JobErrorCode, LevelChange, MessageId, MessageRole, RepositoryError, SessionKind, SessionRef,
    Skill, SkillKey, SkillRepository, Slot, SlotKind, SlotStatus, SlotVerdict, Topic, TopicId,
    TutorRuleError, TutorSessionId, TutorSessionRepository, UserId, Verdict, recall_for,
};
use time::OffsetDateTime;
use tokio::time::Instant;

use crate::diagnostic::DiagnosticPlacement;
use crate::error::AppError;
use crate::grader::{GradeError, Grader, GraderMode, GraderOutput, QuestionToGrade};
use crate::llm_keys::{KeyError, LlmKeys, with_key};
use crate::skill_evidence::{EvidenceOrigin, NewEvidence, SkillEvidence};
use crate::surprise::{SurpriseChecks, SurpriseOutcome, SurpriseSession};
use crate::time_util::now_millis;
use crate::tutor_sessions::TutorSessionService;

/// The state of a slot after a grading attempt.
#[derive(Debug, Clone)]
pub struct Settled {
    /// As stored: `graded` (by this call or by another one that got there
    /// first, with its verdict and feedback), `pending` when the Grader could
    /// not answer, or `void` when the session ended while grading.
    pub slot: Slot,
    /// True only for the call whose verdict was stored: the one that wrote
    /// the evidence.
    pub graded_here: bool,
    /// The level the evidence of this call moved the skill to, if it did.
    pub level_change: Option<LevelChange>,
    /// Why the Grader was not asked, or refused to answer, for a reason that
    /// is no fault of the answer: the owner has no key, the key was rejected,
    /// the provider has no credit, the daily budget is spent. Such a call is
    /// no attempt: the slot is left as it was found (`open` becomes
    /// `pending`). The `tutor_grading` job ends with this code.
    pub blocked: Option<JobErrorCode>,
}

/// Whether a grading looks at the owner's daily token budget before asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetGate {
    /// A chat turn: an exhausted budget stops the call (the slot stays pending).
    Check,
    /// A running `tutor_grading` job: the budget gates the start of a job, not
    /// its run (`jobs.md` §2).
    Skip,
}

/// What asking the Grader came to.
enum Asked {
    Graded(GraderOutput),
    /// The Grader was asked (or could not be: no key, over budget, an answer
    /// that cannot be sent) and gave no usable answer.
    Failed,
    /// Nobody was asked, so it is no attempt and counts nowhere: the shared
    /// deadline was already spent (`None`), or the key, the credit or the budget
    /// stood in the way (the cause).
    NotTried(Option<JobErrorCode>),
}

pub struct SlotGrading {
    sessions: Arc<dyn TutorSessionRepository>,
    chats: Arc<dyn ChatRepository>,
    skills: Arc<dyn SkillRepository>,
    surprise: Arc<SurpriseChecks>,
    /// Writes the evidence of the assessment slots.
    recorder: Arc<SkillEvidence>,
    /// The evidence and the placement of the diagnostic slots.
    diagnostic: Arc<DiagnosticPlacement>,
    grader: Arc<Grader>,
    keys: Arc<LlmKeys>,
    /// Closes the recheck session once its slot is settled (`chat.md` §6.1).
    service: Arc<TutorSessionService>,
    clock: Arc<dyn Clock>,
    /// How long a tool call may wait for the Grader (`chat.md` §6.5).
    timeout: Duration,
}

/// A domain rule that cannot fail with the values built here is a defect.
fn rule_failure(e: TutorRuleError) -> AppError {
    AppError::Storage(Box::new(e))
}

const fn slot_verdict(v: Verdict) -> SlotVerdict {
    match v {
        Verdict::Correct => SlotVerdict::Correct,
        Verdict::Partial => SlotVerdict::Partial,
        Verdict::Incorrect => SlotVerdict::Incorrect,
    }
}

const fn evidence_verdict(v: SlotVerdict) -> EvidenceVerdict {
    match v {
        SlotVerdict::Correct => EvidenceVerdict::Correct,
        SlotVerdict::Partial => EvidenceVerdict::Partial,
        SlotVerdict::Incorrect => EvidenceVerdict::Incorrect,
    }
}

impl SlotGrading {
    #[must_use]
    #[allow(clippy::too_many_arguments)] // wiring of ports, as other services
    pub fn new(
        sessions: Arc<dyn TutorSessionRepository>,
        chats: Arc<dyn ChatRepository>,
        skills: Arc<dyn SkillRepository>,
        surprise: Arc<SurpriseChecks>,
        recorder: Arc<SkillEvidence>,
        diagnostic: Arc<DiagnosticPlacement>,
        grader: Arc<Grader>,
        keys: Arc<LlmKeys>,
        service: Arc<TutorSessionService>,
        clock: Arc<dyn Clock>,
        timeout: Duration,
    ) -> Self {
        Self {
            sessions,
            chats,
            skills,
            surprise,
            recorder,
            diagnostic,
            grader,
            keys,
            service,
            clock,
            timeout,
        }
    }

    /// The instant a tool call must be done grading by. One deadline serves
    /// the retries and the grading of the call, so it never waits twice.
    #[must_use]
    pub fn deadline(&self) -> Instant {
        Instant::now() + self.timeout
    }

    /// Grades the answer to a slot (`open` or `pending`) in `strict` mode
    /// within `deadline`. A Grader that is late, fails, has no key or is over
    /// budget leaves the slot `pending`; storage failures are errors.
    ///
    /// The slot is claimed by storing its verdict (a conditional write on
    /// `open`/`pending`): only the call that wins writes the evidence, from its
    /// own verdict. A call that loses returns the stored slot, whatever it
    /// says, and writes nothing. The evidence follows the claim, so a crash
    /// between the two leaves a graded slot without evidence; the evidence is
    /// keyed by the answer message, so [`Self::ensure_evidence`] (run by the
    /// retries and by a replayed `grade_answer`) writes it later, once.
    ///
    /// When the slot belongs to a recheck session, the session is settled
    /// here too (`TutorSessionService::settle_recheck`): this is the one entry
    /// point of the chat turn and of the `tutor_grading` job.
    ///
    /// The Grader mode follows the slot's kind (`chat.md` §6.3): `integrated`
    /// for the integrated problem (graded against its rubric points, it has no
    /// skill), `strict` for every other kind.
    pub async fn grade_slot(
        &self,
        user: UserId,
        topic: &Topic,
        slot: Slot,
        question_text: &str,
        answer: &ChatMessage,
        deadline: Instant,
    ) -> Result<Settled, AppError> {
        self.grade_slot_gated(
            user,
            topic,
            slot,
            question_text,
            answer,
            deadline,
            BudgetGate::Check,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)] // `grade_slot` plus the budget gate
    async fn grade_slot_gated(
        &self,
        user: UserId,
        topic: &Topic,
        mut slot: Slot,
        question_text: &str,
        answer: &ChatMessage,
        deadline: Instant,
        gate: BudgetGate,
    ) -> Result<Settled, AppError> {
        if slot.plan.skill_key.is_none() && slot.plan.kind != SlotKind::Integrated {
            // `SlotPlan::validate` rules this out: a defect, never worth a retry.
            tracing::error!(slot = %slot.id, kind = %slot.plan.kind, "a slot with no skill cannot be graded");
            return Err(AppError::NotImplemented);
        }
        let asked = self
            .ask_grader(
                user,
                topic,
                &slot,
                question_text,
                &answer.text(),
                deadline,
                gate,
            )
            .await?;
        let settled = match asked {
            Asked::Graded(output) => {
                let verdict = slot_verdict(output.grade.verdict);
                let now = now_millis(self.clock.as_ref());
                slot.grade(
                    question_text.to_owned(),
                    answer.id,
                    verdict,
                    Some(output.grade.feedback),
                    now,
                )
                .map_err(rule_failure)?;
                let (slot, won) = self.claim(user, slot).await?;
                // Only the winner records: a loser's verdict is not the one stored.
                let level_change = if won {
                    self.ensure_evidence(user, topic, &slot).await?
                } else {
                    None
                };
                Settled {
                    slot,
                    graded_here: won,
                    level_change,
                    blocked: None,
                }
            }
            Asked::Failed | Asked::NotTried(_) => {
                let blocked = match asked {
                    Asked::NotTried(cause) => cause,
                    _ => None,
                };
                if slot.status == SlotStatus::Open {
                    // The answer is kept: the retries grade it later.
                    slot.leave_pending(question_text.to_owned(), answer.id)
                        .map_err(rule_failure)?;
                } else if matches!(asked, Asked::Failed) {
                    slot.count_retry().map_err(rule_failure)?;
                } else {
                    // Not an attempt: nothing to write.
                    return Ok(Settled {
                        slot,
                        graded_here: false,
                        level_change: None,
                        blocked,
                    });
                }
                let (slot, _) = self.claim(user, slot).await?;
                Settled {
                    slot,
                    graded_here: false,
                    level_change: None,
                    blocked,
                }
            }
        };
        // A diagnostic slot graded after its session finished places the skill
        // it was holding up (chat.md §6.5). Only the winner of the claim gets
        // here with `graded_here`.
        if settled.graded_here
            && settled.slot.status == SlotStatus::Graded
            && settled.slot.plan.kind == SlotKind::Diagnostic
        {
            self.diagnostic
                .settle_late(user, topic, &settled.slot)
                .await?;
        }
        if settled.slot.status != SlotStatus::Open {
            self.service
                .settle_recheck(user, settled.slot.session_id, settled.level_change.clone())
                .await?;
            self.service
                .settle_assessment(user, settled.slot.session_id)
                .await?;
        }
        Ok(settled)
    }

    /// Grades again the slots of the session that stayed `pending` (§6.5),
    /// except the one answered by `skip_answer`: that answer was just tried in
    /// this very turn, and its slot is left as that call found it. Also writes the evidence a graded slot is missing (a
    /// crash between the verdict and the evidence). Returns what each pass
    /// settled.
    pub async fn retry_pending(
        &self,
        user: UserId,
        topic: &Topic,
        session: TutorSessionId,
        skip_answer: Option<MessageId>,
        deadline: Instant,
    ) -> Result<Vec<Settled>, AppError> {
        let mut settled = Vec::new();
        for slot in self.sessions.slots(user, session).await? {
            // Whatever the answer of this turn did to its slot (graded here,
            // lost to another call, left pending) is already settled: its
            // evidence is the business of whoever claimed it, and a replay
            // repairs it, so the pass does not race the call that is writing it.
            if skip_answer.is_some() && slot.answer_message_id == skip_answer {
                continue;
            }
            let one = match slot.status {
                SlotStatus::Graded => self.repair(user, topic, slot).await?,
                SlotStatus::Pending => {
                    self.retry_slot(user, topic, slot, deadline, BudgetGate::Check)
                        .await?
                }
                _ => None,
            };
            settled.extend(one);
        }
        Ok(settled)
    }

    /// The part of a retry pass for a `graded` slot: writes the evidence it is
    /// missing and settles its recheck session. `Some` only when that moved a
    /// level.
    pub async fn repair(
        &self,
        user: UserId,
        topic: &Topic,
        slot: Slot,
    ) -> Result<Option<Settled>, AppError> {
        let level_change = self.ensure_evidence(user, topic, &slot).await?;
        // A crash after the verdict also left a recheck session
        // open: settling it again is a no-op when nothing changed.
        self.service
            .settle_recheck(user, slot.session_id, level_change.clone())
            .await?;
        self.service
            .settle_assessment(user, slot.session_id)
            .await?;
        // And a diagnostic skill waiting for this slot unplaced: a no-op too
        // when the session is not finished or the skill is placed.
        if slot.plan.kind == SlotKind::Diagnostic && slot.status == SlotStatus::Graded {
            self.diagnostic.settle_late(user, topic, &slot).await?;
        }
        Ok(level_change.is_some().then_some(Settled {
            slot,
            graded_here: false,
            level_change,
            blocked: None,
        }))
    }

    /// One grading attempt of a `pending` slot within `deadline`: the part of
    /// a retry pass the `tutor_grading` job runs slot by slot, each with its own
    /// deadline. `None` when the slot cannot be graded: it has no skill and is not
    /// the integrated problem, its answer is gone (the chat was deleted with its topic) or it is
    /// longer than a message can be, so the Grader can never be sent it.
    pub async fn retry_slot(
        &self,
        user: UserId,
        topic: &Topic,
        slot: Slot,
        deadline: Instant,
        gate: BudgetGate,
    ) -> Result<Option<Settled>, AppError> {
        let Some(answer_id) = slot.answer_message_id else {
            tracing::error!(slot = %slot.id, "a pending slot without an answer");
            return Ok(None);
        };
        if slot.plan.skill_key.is_none() && slot.plan.kind != SlotKind::Integrated {
            tracing::error!(slot = %slot.id, "a pending slot with no skill is not retried");
            return Ok(None);
        }
        let Some(answer) = self.chats.get(topic.id, answer_id).await? else {
            return Ok(None);
        };
        if answer.text().chars().count() > MESSAGE_TEXT_MAX_CHARS {
            tracing::warn!(slot = %slot.id, "a pending answer longer than a message cannot be graded");
            return Ok(None);
        }
        let question = slot.question_text.clone().unwrap_or_default();
        Ok(Some(
            self.grade_slot_gated(user, topic, slot, &question, &answer, deadline, gate)
                .await?,
        ))
    }

    #[allow(clippy::too_many_arguments)] // the inputs of one Grader call
    async fn ask_grader(
        &self,
        user: UserId,
        topic: &Topic,
        slot: &Slot,
        question_text: &str,
        answer: &str,
        deadline: Instant,
        gate: BudgetGate,
    ) -> Result<Asked, AppError> {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(Asked::NotTried(None));
        }
        if answer.chars().count() > MESSAGE_TEXT_MAX_CHARS {
            tracing::warn!(slot = %slot.id, "an answer longer than a message: left pending");
            return Ok(Asked::Failed);
        }
        // The integrated problem has no skill: it is about the topic as a whole.
        let objective = match &slot.plan.skill_key {
            Some(skill_key) => self.skill(user, topic.id, skill_key).await?.map_or_else(
                || skill_key.to_string(),
                |s| format!("{}: {}", s.name, s.description),
            ),
            None if slot.plan.kind == SlotKind::Integrated => topic.title.as_str().to_owned(),
            None => return Ok(Asked::Failed),
        };
        let mode = if slot.plan.kind == SlotKind::Integrated {
            GraderMode::Integrated {
                points: slot.plan.rubric_points.clone(),
            }
        } else {
            GraderMode::Strict
        };
        // A missing key or an exhausted budget never fails the call: the slot
        // stays `pending` (`users.md` §3), and it is no attempt.
        let budget = match gate {
            BudgetGate::Check => self.keys.check_budget(user).await,
            BudgetGate::Skip => Ok(()),
        };
        let key = match budget {
            Ok(()) => match self.keys.for_user(user).await {
                Ok(key) => key,
                Err(KeyError::Missing | KeyError::Unreadable) => {
                    return Ok(Asked::NotTried(Some(JobErrorCode::LlmKeyMissing)));
                }
                Err(KeyError::Storage(_)) => return Ok(Asked::Failed),
            },
            Err(AppError::LlmBudgetExceeded { .. }) => {
                return Ok(Asked::NotTried(Some(JobErrorCode::LlmBudgetExceeded)));
            }
            Err(_) => return Ok(Asked::Failed),
        };
        let question = QuestionToGrade {
            title: topic.title.as_str(),
            objective: &objective,
            question: question_text.to_owned(),
            rubric: slot.plan.rubric.as_deref(),
            max_chars: MESSAGE_TEXT_MAX_CHARS,
        };
        let left = deadline.saturating_duration_since(Instant::now());
        let call = with_key(
            user,
            key,
            self.grader
                .grade_question(&question, answer, topic.language, &mode),
        );
        Ok(match tokio::time::timeout(left, call).await {
            Ok(Ok(output)) => Asked::Graded(output),
            // The provider refused the key or has no credit: no answer can
            // be graded until the owner fixes it, so it is no attempt.
            Ok(Err(GradeError::CallFailed(code))) => {
                tracing::warn!(slot = %slot.id, code, "grading refused; the slot stays pending");
                code.parse()
                    .map_or(Asked::Failed, |c| Asked::NotTried(Some(c)))
            }
            Ok(Err(e)) => {
                tracing::warn!(slot = %slot.id, error = %e, "grading failed; the slot stays pending");
                Asked::Failed
            }
            Err(_) => {
                tracing::warn!(slot = %slot.id, "grading timed out; the slot stays pending");
                Asked::Failed
            }
        })
    }

    /// Writes the slot: the claim. `Ok((slot, true))` when this write is the
    /// stored state; `Ok((stored, false))` when the slot was settled by someone
    /// else meanwhile (graded by another call, or made `void` by the end of
    /// the session): the stored state is the answer.
    async fn claim(&self, user: UserId, slot: Slot) -> Result<(Slot, bool), AppError> {
        match self.sessions.update_slot(user, &slot).await {
            Ok(()) => Ok((slot, true)),
            Err(RepositoryError::Conflict) => {
                let stored = self
                    .sessions
                    .slots(user, slot.session_id)
                    .await?
                    .into_iter()
                    .find(|s| s.id == slot.id)
                    .ok_or(AppError::NotFound)?;
                Ok((stored, false))
            }
            Err(e) => Err(e.into()),
        }
    }

    /// The evidence of a graded slot, from the verdict stored on it. The
    /// surprise check and the diagnostic write evidence; the assessment kinds
    /// are graded the same way and record theirs where their stage defines it.
    /// A diagnostic answer never moves a level here: the placement does, at
    /// the end of the session, so the answer reports no `LevelChange`.
    ///
    /// It is keyed by the answer message, so calling it again for a slot that
    /// has its evidence writes nothing and answers `None`.
    pub async fn ensure_evidence(
        &self,
        user: UserId,
        topic: &Topic,
        slot: &Slot,
    ) -> Result<Option<LevelChange>, AppError> {
        if slot.plan.kind == SlotKind::Diagnostic {
            if let (SlotStatus::Graded, Some(verdict)) = (slot.status, slot.verdict) {
                let answered_at = self.answered_at(topic, slot).await?;
                self.diagnostic
                    .record_answer(user, topic, slot, evidence_verdict(verdict), answered_at)
                    .await?;
            }
            return Ok(None);
        }
        if matches!(slot.plan.kind, SlotKind::Branch | SlotKind::FinalSkill) {
            return self.assessment_evidence(user, topic, slot).await;
        }
        let (SlotKind::Surprise, Some(skill_key), Some(verdict), Some(answer_message)) = (
            slot.plan.kind,
            &slot.plan.skill_key,
            slot.verdict,
            slot.answer_message_id,
        ) else {
            return Ok(None);
        };
        if slot.status != SlotStatus::Graded {
            return Ok(None);
        }
        let before = self.skill(user, topic.id, skill_key).await?;
        let answered_at = self.answered_at(topic, slot).await?;
        let outcome = SurpriseOutcome {
            skill_key: skill_key.clone(),
            verdict: evidence_verdict(verdict),
            probe: slot.plan.probe,
            session: SurpriseSession::Chat {
                session: slot.session_id.as_uuid(),
                answer_message,
            },
            answered_at,
        };
        if !self.surprise.record_outcome(user, topic, outcome).await? {
            return Ok(None);
        }
        let after = self.skill(user, topic.id, skill_key).await?;
        Ok(match (before, after) {
            (Some(b), Some(a)) if b.level != a.level => Some(LevelChange {
                skill_key: skill_key.clone(),
                from: b.level,
                to: a.level,
            }),
            _ => None,
        })
    }

    /// The evidence of a graded `branch` or `final_skill` slot (`skills.md`
    /// §6, §7.8): source `branch_assessment` or `final_assessment`, open and
    /// unprompted, dated by the answer message. A `correct` is a pass, anything
    /// else a `fail` that demotes at once (§7.3), even if the assessment is
    /// abandoned later. One row per answer message, so a repeat writes nothing.
    /// `integrated` has no skill and no evidence.
    async fn assessment_evidence(
        &self,
        user: UserId,
        topic: &Topic,
        slot: &Slot,
    ) -> Result<Option<LevelChange>, AppError> {
        let (Some(skill_key), Some(verdict), Some(answer_message)) =
            (&slot.plan.skill_key, slot.verdict, slot.answer_message_id)
        else {
            return Ok(None);
        };
        if slot.status != SlotStatus::Graded {
            return Ok(None);
        }
        let source = if slot.plan.kind == SlotKind::Branch {
            EvidenceSource::BranchAssessment
        } else {
            EvidenceSource::FinalAssessment
        };
        let before = self.skill(user, topic.id, skill_key).await?;
        let new = NewEvidence {
            skill_key: skill_key.clone(),
            source,
            verdict: evidence_verdict(verdict),
            recall: recall_for(source, 1, false),
            exercise_class: ExerciseClass::Open,
            probe: slot.plan.probe,
            session: Some(SessionRef {
                kind: SessionKind::Chat,
                id: slot.session_id.as_uuid(),
            }),
            lesson_id: None,
            block_id: None,
            origin: EvidenceOrigin::ChatAnswer(answer_message.as_uuid()),
            answered_at: self.answered_at(topic, slot).await?,
            explained: false,
        };
        if !self.recorder.record(user, topic, new).await? {
            return Ok(None);
        }
        let after = self.skill(user, topic.id, skill_key).await?;
        Ok(match (before, after) {
            (Some(b), Some(a)) if b.level != a.level => Some(LevelChange {
                skill_key: skill_key.clone(),
                from: b.level,
                to: a.level,
            }),
            _ => None,
        })
    }

    /// When the person gave the answer of the slot: the message's own time,
    /// so a grading retried or settled much later (the pending retries, the
    /// `tutor_grading` job, a replay) dates its evidence like the first try
    /// would have. The time of the grading stands in for a message that is gone.
    async fn answered_at(&self, topic: &Topic, slot: &Slot) -> Result<OffsetDateTime, AppError> {
        let message = match slot.answer_message_id {
            Some(id) => self.chats.get(topic.id, id).await?,
            None => None,
        };
        Ok(message.map_or_else(|| now_millis(self.clock.as_ref()), |m| m.created_at))
    }

    /// The skill as it is stored now, if the topic still has it.
    pub async fn skill(
        &self,
        user: UserId,
        topic: TopicId,
        key: &SkillKey,
    ) -> Result<Option<Skill>, AppError> {
        Ok(self
            .skills
            .branches(user, topic)
            .await?
            .into_iter()
            .flat_map(|b| b.skills)
            .find(|s| s.key == *key))
    }
}

/// Whether the message is a person's, which is what a slot's answer must be.
#[must_use]
pub fn is_person_message(message: &ChatMessage) -> bool {
    message.role == MessageRole::User
}
