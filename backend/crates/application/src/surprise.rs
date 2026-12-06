//! Surprise checks in socratic mode (`docs/contracts/skills.md` §7.6-§7.7):
//! which skill a lesson or the chat checks, and how the verdict is recorded.
//!
//! This stage only decides and records. Inserting the check into a generated
//! lesson and offering it in chat belong to the flows that call it.

use std::sync::Arc;

use domain::{
    AttemptId, Clock, EvidenceRepository, EvidenceVerdict, LessonId, MessageId, Probe, SessionKind,
    SessionRef, Skill, SkillKey, SkillRepository, SkillsState, Topic, TopicMode, UserId,
    chat_surprise_due, surprise_candidate, surprise_probe,
};
use uuid::Uuid;

use crate::error::AppError;
use crate::skill_evidence::{EvidenceOrigin, SkillEvidence, surprise_check_evidence};
use crate::time_util::now_millis;

/// The skill a surprise check is about and how it must probe it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurpriseChoice {
    pub skill_key: SkillKey,
    pub probe: Probe,
}

/// Where a surprise-check answer was given. It also carries the idempotence
/// key: an attempt of a lesson, or the id of the learner's message in chat.
#[derive(Debug, Clone)]
pub enum SurpriseSession {
    Lesson {
        lesson: LessonId,
        block_id: String,
        attempt: AttemptId,
    },
    Chat {
        /// The `TutorSession`.
        session: Uuid,
        /// The learner's answer message in the chat (`skills.md` §6): the
        /// evidence row takes its id, so recording an answer twice writes
        /// nothing. Read from the stored chat, never taken from the client.
        answer_message: MessageId,
    },
}

/// A graded surprise-check answer.
#[derive(Debug, Clone)]
pub struct SurpriseOutcome {
    pub skill_key: SkillKey,
    /// `correct` passes; `partial` and `incorrect` both fail (§6).
    pub verdict: EvidenceVerdict,
    /// The probe the check was asked with.
    pub probe: Probe,
    pub session: SurpriseSession,
    /// Used for lesson attempts; a chat answer is dated by the server clock.
    pub answered_at: time::OffsetDateTime,
}

pub struct SurpriseChecks {
    skills: Arc<dyn SkillRepository>,
    evidence: Arc<dyn EvidenceRepository>,
    recorder: Arc<SkillEvidence>,
    clock: Arc<dyn Clock>,
}

impl SurpriseChecks {
    #[must_use]
    pub fn new(
        skills: Arc<dyn SkillRepository>,
        evidence: Arc<dyn EvidenceRepository>,
        recorder: Arc<SkillEvidence>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            skills,
            evidence,
            recorder,
            clock,
        }
    }

    /// The surprise check for a lesson being generated (§7.7: at most one per
    /// lesson, chosen at generation). `None` in standard mode, before the map is
    /// confirmed, or when no skill is a candidate.
    pub async fn pick_for_lesson(
        &self,
        user: UserId,
        topic: &Topic,
    ) -> Result<Option<SurpriseChoice>, AppError> {
        self.pick(user, topic).await
    }

    /// The surprise check to offer when the learner opens the Tutor: the same
    /// pick, only if the topic has had no chat surprise check for 48 hours. The
    /// time comes from the evidence; lesson surprise checks do not count.
    pub async fn pick_for_chat(
        &self,
        user: UserId,
        topic: &Topic,
    ) -> Result<Option<SurpriseChoice>, AppError> {
        if !is_socratic_confirmed(topic) {
            return Ok(None);
        }
        let last = self
            .evidence
            .last_surprise_check_at(user, topic.id, SessionKind::Chat)
            .await?;
        if !chat_surprise_due(last, now_millis(self.clock.as_ref())) {
            return Ok(None);
        }
        self.pick(user, topic).await
    }

    async fn pick(&self, user: UserId, topic: &Topic) -> Result<Option<SurpriseChoice>, AppError> {
        if !is_socratic_confirmed(topic) {
            return Ok(None);
        }
        let branches = self.skills.branches(user, topic.id).await?;
        // The candidate rule only looks at active skills.
        let skills: Vec<Skill> = branches.into_iter().flat_map(|b| b.skills).collect();
        let Some(skill) = surprise_candidate(&skills, now_millis(self.clock.as_ref())) else {
            return Ok(None);
        };
        self.choice_for(user, topic, skill).await.map(Some)
    }

    /// The check for one given skill, with the probe it still needs. Used by
    /// the recheck step, which names its skill: the 48 hour rule of chat does
    /// not apply to it. `None` when the skill is not an active skill of the
    /// topic, or outside socratic mode.
    pub async fn choice_of_skill(
        &self,
        user: UserId,
        topic: &Topic,
        skill_key: &SkillKey,
    ) -> Result<Option<SurpriseChoice>, AppError> {
        if !is_socratic_confirmed(topic) {
            return Ok(None);
        }
        let branches = self.skills.branches(user, topic.id).await?;
        let found = branches
            .iter()
            .flat_map(|b| &b.skills)
            .find(|s| s.key == *skill_key && s.status == domain::SkillStatus::Active);
        match found {
            Some(skill) => self.choice_for(user, topic, skill).await.map(Some),
            None => Ok(None),
        }
    }

    async fn choice_for(
        &self,
        user: UserId,
        topic: &Topic,
        skill: &Skill,
    ) -> Result<SurpriseChoice, AppError> {
        let target = topic.target_level.level();
        // The history only matters for the one case that needs a specific probe.
        let history = if skill.level.get() == 4 && target.get() == 5 {
            self.evidence
                .list_for_skill(user, topic.id, &skill.key)
                .await?
                .into_iter()
                .map(|r| r.evidence)
                .collect()
        } else {
            Vec::new()
        };
        Ok(SurpriseChoice {
            skill_key: skill.key.clone(),
            probe: surprise_probe(skill, target, &history),
        })
    }

    /// Records the verdict of a surprise check as `surprise_check` evidence
    /// (§6, §7.3, §7.6): `correct` is a pass with unprompted recall, which
    /// counts for promotion at any level; `partial` and `incorrect` fail and
    /// lower the level by one when the demotion rules allow. Either way the
    /// skill's recheck is cleared. `Ok(false)` when nothing was written: the
    /// skill is not an active skill of the topic, the answer was already
    /// recorded, or the verdict is not a grade of an answer.
    ///
    /// A lesson's graded attempts on a surprise-check block reach the same
    /// evidence through `SkillEvidence::record_lesson_attempts`, built by the
    /// same function, so the two cannot drift.
    pub async fn record_outcome(
        &self,
        user: UserId,
        topic: &Topic,
        outcome: SurpriseOutcome,
    ) -> Result<bool, AppError> {
        // §7.7: surprise checks exist only in socratic mode, over a confirmed map.
        if !is_socratic_confirmed(topic) {
            return Ok(false);
        }
        let answered_at = outcome.answered_at;
        let (session, origin, lesson_id, block_id) = match outcome.session {
            SurpriseSession::Lesson {
                lesson,
                block_id,
                attempt,
            } => (
                SessionRef {
                    kind: SessionKind::Lesson,
                    id: lesson.as_uuid(),
                },
                EvidenceOrigin::Attempt(attempt),
                Some(lesson),
                Some(block_id),
            ),
            SurpriseSession::Chat {
                session,
                answer_message,
            } => {
                // A chat answer is dated by its message, which the server
                // wrote (the caller passes that time): the 48 h chat gap is
                // read from it, so a client time cannot move it, and a
                // grading that comes later does not push it forward.
                (
                    SessionRef {
                        kind: SessionKind::Chat,
                        id: session,
                    },
                    EvidenceOrigin::ChatAnswer(answer_message.as_uuid()),
                    None,
                    None,
                )
            }
        };
        let mut new = surprise_check_evidence(
            outcome.skill_key,
            outcome.verdict,
            outcome.probe,
            session,
            answered_at,
            origin,
        );
        new.lesson_id = lesson_id;
        new.block_id = block_id;
        self.recorder.record(user, topic, new).await
    }
}

fn is_socratic_confirmed(topic: &Topic) -> bool {
    topic.tutoring_mode == TopicMode::Socratic && topic.skills_state == SkillsState::Confirmed
}
