//! The diagnostic held in chat (`docs/contracts/chat.md` §6, `skills.md` §7.4):
//! the slots of the plan, the evidence of the answers, and the placement that
//! sets the levels when the session ends.
//!
//! The pure rules (which question is next, which level a skill is placed at)
//! live in `domain::placement`; this is the part that reads and writes. It does
//! not finish the session: the exam tools do, with the result computed here.

use std::sync::Arc;

use time::OffsetDateTime;

use domain::{
    BranchStatus, Clock, DIAGNOSTIC_PROBE, EvidenceRecord, EvidenceRepository, EvidenceResult,
    EvidenceSource, EvidenceVerdict, ExerciseClass, IdGenerator, LessonId, LessonRepository,
    LessonStatus, LevelChange, Placement, RepositoryError, SessionKind, SessionRef, SessionResult,
    Skill, SkillKey, SkillRepository, Slot, SlotId, SlotKind, SlotPlan, SlotStatus, Topic,
    TopicEvent, TopicEventPayload, TopicEventPublisher, TutorMode, TutorRuleError, TutorSession,
    TutorSessionRepository, TutorSessionStatus, UserId, diagnostic_placement,
    diagnostic_questions_left, next_diagnostic_question, placed_levels, recall_for,
};
use serde_json::{Map, Value, json};

use crate::error::AppError;
use crate::skill_evidence::{EvidenceOrigin, NewEvidence, SkillEvidence};
use crate::time_util::now_millis;
use crate::tutor_sessions::surprise_rubric;

/// Tries to hand out a slot before giving up on a session that keeps changing
/// under it.
const MAX_TRIES: usize = 3;

/// A rule that cannot fail with the values built here is a defect.
fn rule_failure(e: TutorRuleError) -> AppError {
    AppError::Storage(Box::new(e))
}

/// The end of a diagnostic session: what to finish it with and what the Tutor
/// may report.
#[derive(Debug, Clone, PartialEq)]
pub struct Completed {
    pub result: SessionResult,
    /// `{"levels": {skill: level}, "under_evaluation": [skill]}`.
    pub summary: Value,
    /// The slots that were `pending` in the read this result comes from: one
    /// graded since needs the late placement (`settle_late`) once the session
    /// is finished.
    pub pending_slots: Vec<SlotId>,
}

pub struct DiagnosticPlacement {
    sessions: Arc<dyn TutorSessionRepository>,
    skills: Arc<dyn SkillRepository>,
    evidence: Arc<dyn EvidenceRepository>,
    /// Tells whether a lesson diagnostic was completed (`is_first_diagnosis`).
    lessons: Arc<dyn LessonRepository>,
    recorder: Arc<SkillEvidence>,
    events: Arc<dyn TopicEventPublisher>,
    clock: Arc<dyn Clock>,
    ids: Arc<dyn IdGenerator>,
}

impl DiagnosticPlacement {
    #[must_use]
    #[allow(clippy::too_many_arguments)] // wiring of ports, as other services
    pub fn new(
        sessions: Arc<dyn TutorSessionRepository>,
        skills: Arc<dyn SkillRepository>,
        evidence: Arc<dyn EvidenceRepository>,
        lessons: Arc<dyn LessonRepository>,
        recorder: Arc<SkillEvidence>,
        events: Arc<dyn TopicEventPublisher>,
        clock: Arc<dyn Clock>,
        ids: Arc<dyn IdGenerator>,
    ) -> Self {
        Self {
            sessions,
            skills,
            evidence,
            lessons,
            recorder,
            events,
            clock,
            ids,
        }
    }

    /// The skills of the session's branch (active ones, by position) and the
    /// branch status. Empty when the branch is gone.
    async fn branch(
        &self,
        user: UserId,
        topic: &Topic,
        session: &TutorSession,
    ) -> Result<(Vec<Skill>, Option<BranchStatus>), AppError> {
        let Some(key) = &session.branch_key else {
            return Ok((Vec::new(), None));
        };
        let found = self
            .skills
            .branches(user, topic.id)
            .await?
            .into_iter()
            .find(|b| b.key == *key);
        Ok(found.map_or((Vec::new(), None), |b| (b.skills, Some(b.status))))
    }

    /// The open slot of the session, creating the next question of the plan
    /// when there is none. `None` when the plan is exhausted: the diagnostic
    /// is over. Slots are made one at a time as the Tutor asks for them, so the
    /// plan follows the verdicts already graded.
    pub async fn open_or_next_slot(
        &self,
        user: UserId,
        topic: &Topic,
        session: &TutorSession,
    ) -> Result<Option<Slot>, AppError> {
        for _ in 0..MAX_TRIES {
            if let Some(open) = self.sessions.open_slot(user, session.id).await? {
                return Ok(Some(open));
            }
            let (skills, _) = self.branch(user, topic, session).await?;
            let slots = self.sessions.slots(user, session.id).await?;
            let Some((skill_key, difficulty)) = next_diagnostic_question(&skills, &slots) else {
                return Ok(None);
            };
            let description = skills
                .iter()
                .find(|s| s.key == skill_key)
                .map_or_else(String::new, |s| s.description.clone());
            let plan = SlotPlan {
                kind: SlotKind::Diagnostic,
                skill_key: Some(skill_key),
                difficulty: Some(difficulty),
                probe: DIAGNOSTIC_PROBE,
                prepared_text: None,
                rubric: Some(surprise_rubric(&description, DIAGNOSTIC_PROBE)),
                rubric_points: Vec::new(),
            };
            let slot = Slot::new(
                SlotId::new(self.ids.new_id()),
                session.id,
                u32::try_from(slots.len()).unwrap_or(u32::MAX),
                plan,
                now_millis(self.clock.as_ref()),
            )
            .map_err(rule_failure)?;
            match self.sessions.create_slot(user, &slot).await {
                Ok(()) => return Ok(Some(slot)),
                // Another call handed out a question first: read again.
                Err(RepositoryError::Conflict | RepositoryError::Duplicate) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Err(AppError::Conflict(
            crate::error::ConflictReason::SessionClosed,
        ))
    }

    /// Questions still to ask after the ones in the session (an upper bound,
    /// see `domain::placement`).
    pub async fn questions_left(
        &self,
        user: UserId,
        topic: &Topic,
        session: &TutorSession,
    ) -> Result<usize, AppError> {
        let (skills, _) = self.branch(user, topic, session).await?;
        let slots = self.sessions.slots(user, session.id).await?;
        Ok(diagnostic_questions_left(&skills, &slots))
    }

    /// The evidence of a graded diagnostic slot, from its stored verdict
    /// (`skills.md` §6): source `diagnostic`, open, unprompted, one row per
    /// answer message, so a second call writes nothing. `answered_at` is when
    /// the person answered, not when the grading got done (a retry comes
    /// later). It never promotes: the level is set by the placement at the end
    /// of the session.
    pub async fn record_answer(
        &self,
        user: UserId,
        topic: &Topic,
        slot: &Slot,
        verdict: EvidenceVerdict,
        answered_at: OffsetDateTime,
    ) -> Result<(), AppError> {
        let (Some(skill_key), Some(answer)) = (&slot.plan.skill_key, slot.answer_message_id) else {
            return Ok(());
        };
        let new = NewEvidence {
            skill_key: skill_key.clone(),
            source: EvidenceSource::Diagnostic,
            verdict,
            recall: recall_for(EvidenceSource::Diagnostic, 1, false),
            exercise_class: ExerciseClass::Open,
            probe: slot.plan.probe,
            session: Some(SessionRef {
                kind: SessionKind::Chat,
                id: slot.session_id.as_uuid(),
            }),
            lesson_id: None,
            block_id: None,
            origin: EvidenceOrigin::ChatAnswer(answer.as_uuid()),
            answered_at,
            explained: false,
        };
        self.recorder
            .record_without_target(user, topic.id, new)
            .await?;
        Ok(())
    }

    /// Ends the diagnostic: places every skill the answers decide and moves the
    /// branch on. Safe to run again after a crash: a skill already placed is
    /// left as it is. The session itself is finished by the caller, last, so
    /// a crash here is re-run by the next `next_question`.
    pub async fn complete(
        &self,
        user: UserId,
        topic: &Topic,
        session: &TutorSession,
    ) -> Result<Completed, AppError> {
        let (skills, branch_status) = self.branch(user, topic, session).await?;
        let slots = self.sessions.slots(user, session.id).await?;
        let mut level_changes = Vec::new();
        let mut placed = Vec::new();
        let mut under_evaluation = Vec::new();
        for skill in skills
            .iter()
            .filter(|s| s.status == domain::SkillStatus::Active)
        {
            match diagnostic_placement(&skills, &slots, &skill.key) {
                Placement::Placed(level) => {
                    level_changes.extend(self.place(user, topic, session, skill, level).await?);
                    placed.push(skill.key.clone());
                }
                Placement::UnderEvaluation => under_evaluation.push(skill.key.clone()),
                Placement::Unplaced => {}
            }
        }
        // "No finished diagnosis" is what makes a branch a diagnostic step
        // (`skills.md` §9 rule 6): it is over now, whatever is still pending.
        if matches!(
            branch_status,
            Some(BranchStatus::NotStarted | BranchStatus::Diagnosing)
        ) && let Some(key) = &session.branch_key
        {
            match self
                .skills
                .set_branch_status(user, topic.id, key, BranchStatus::Learning)
                .await
            {
                Ok(()) | Err(RepositoryError::NotFound) => {}
                Err(e) => return Err(e.into()),
            }
        }
        // The levels the Tutor may report are the ones now stored.
        let (after, _) = self.branch(user, topic, session).await?;
        let mut levels = Map::new();
        for key in &placed {
            if let Some(s) = after.iter().find(|s| s.key == *key) {
                levels.insert(key.to_string(), json!(s.level.get()));
            }
        }
        let pending_slots: Vec<SlotId> = slots
            .iter()
            .filter(|s| s.status == SlotStatus::Pending)
            .map(|s| s.id)
            .collect();
        Ok(Completed {
            result: SessionResult {
                passed: None,
                level_changes,
                pending_count: u32::try_from(pending_slots.len()).unwrap_or(u32::MAX),
            },
            pending_slots,
            summary: json!({
                "levels": levels,
                "under_evaluation": under_evaluation.iter().map(SkillKey::as_str).collect::<Vec<_>>(),
            }),
        })
    }

    /// The hook of a slot settled after its session finished (`chat.md` §6.5):
    /// the skill it was waiting on is placed now and the session's `result`
    /// follows, with `session_updated`. Called by the grading that stored the
    /// verdict (a Tutor turn or the `tutor_grading` job), and by the job that
    /// voids the slot: `diagnostic_placement` then places the skill on its
    /// medium question alone, or leaves it unplaced. A session that is
    /// not a finished diagnostic (an abandoned one never applies a placement),
    /// or a skill that is still waiting for another question, is left alone.
    pub async fn settle_late(
        &self,
        user: UserId,
        topic: &Topic,
        slot: &Slot,
    ) -> Result<(), AppError> {
        let Some(mut session) = self.sessions.get_session(user, slot.session_id).await? else {
            return Ok(());
        };
        if session.mode != TutorMode::Diagnostic
            || session.status != TutorSessionStatus::Finished
            || slot.plan.kind != SlotKind::Diagnostic
        {
            return Ok(());
        }
        let Some(skill_key) = &slot.plan.skill_key else {
            return Ok(());
        };
        let (skills, _) = self.branch(user, topic, &session).await?;
        let slots = self.sessions.slots(user, session.id).await?;
        let mut result = session.result.clone().unwrap_or(SessionResult {
            passed: None,
            level_changes: Vec::new(),
            pending_count: 0,
        });
        if let Placement::Placed(level) = diagnostic_placement(&skills, &slots, skill_key)
            && let Some(skill) = skills.iter().find(|s| s.key == *skill_key)
            && let Some(change) = self.place(user, topic, &session, skill, level).await?
            && !result.level_changes.contains(&change)
        {
            result.level_changes.push(change);
        }
        let pending = slots
            .iter()
            .filter(|s| s.status == SlotStatus::Pending)
            .count();
        result.pending_count = u32::try_from(pending).unwrap_or(u32::MAX);
        if session.result.as_ref() == Some(&result) {
            return Ok(());
        }
        match self
            .sessions
            .update_finished_result(user, session.id, &result)
            .await
        {
            Ok(()) => {}
            // Not a finished diagnostic any more: nothing to update.
            Err(RepositoryError::Conflict) => return Ok(()),
            Err(e) => return Err(e.into()),
        }
        session.result = Some(result);
        self.events.publish(TopicEvent {
            topic_id: session.topic_id,
            at: now_millis(self.clock.as_ref()),
            payload: TopicEventPayload::SessionUpdated(session),
        });
        Ok(())
    }

    /// Applies the placement `level` to the skill (`skills.md` §7.4).
    ///
    /// `level_changed_at` is the `created_at` of the diagnostic evidence the
    /// placement counts as the first check toward the next level (the earliest
    /// pass of the session; with no pass, the last answer), read back from the
    /// stored rows, and it is only touched when the level moves. A skill
    /// already placed by this session is left alone, so a replay never undoes
    /// what changed the level since. `None` when the level did not change.
    async fn place(
        &self,
        user: UserId,
        topic: &Topic,
        session: &TutorSession,
        skill: &Skill,
        level: u8,
    ) -> Result<Option<LevelChange>, AppError> {
        let history = self
            .evidence
            .list_for_skill(user, topic.id, &skill.key)
            .await?;
        let diagnostic = |r: &&EvidenceRecord| r.evidence.source == EvidenceSource::Diagnostic;
        let own = |r: &&EvidenceRecord| {
            r.evidence
                .session
                .is_some_and(|s| s.kind == SessionKind::Chat && s.id == session.id.as_uuid())
        };
        let mine: Vec<&EvidenceRecord> = history.iter().filter(diagnostic).filter(own).collect();
        let stamp_row = mine
            .iter()
            .filter(|r| r.evidence.result == EvidenceResult::Pass)
            .min_by_key(|r| r.evidence.created_at)
            .or_else(|| mine.iter().max_by_key(|r| r.evidence.created_at));
        let Some(stamp) = stamp_row.map(|r| r.evidence.created_at) else {
            tracing::error!(skill = %skill.key, session = %session.id, "a placed skill with no diagnostic evidence: not placed");
            return Ok(None);
        };
        // The current state, not the one the caller read: the placement is
        // decided against what is stored now.
        let Some(current) = self
            .skills
            .branches(user, topic.id)
            .await?
            .into_iter()
            .flat_map(|b| b.skills)
            .find(|s| s.key == skill.key)
        else {
            return Ok(None);
        };
        if !current.estimated && current.level_changed_at.is_some_and(|at| at >= stamp) {
            // Placed by this very session before (a replay after a crash
            // between the placement and the end of the session): the change it
            // made is reported again, the same as the first run did. The level
            // it started from is the one stored on the evidence, which was
            // written before any placement. Anything else that stamped the level
            // later is not this session's change.
            let replay = (current.level_changed_at == Some(stamp))
                .then(|| stamp_row.map(|r| r.level_before))
                .flatten()
                .filter(|from| *from != current.level)
                .map(|from| LevelChange {
                    skill_key: skill.key.clone(),
                    from,
                    to: current.level,
                });
            return Ok(replay);
        }
        let first = self
            .is_first_diagnosis(user, topic, &skill.key, &history, session)
            .await?;
        let (new_level, peak) = placed_levels(&current, level, first);
        let mut moved = current.clone();
        moved.estimated = false;
        moved.peak_level = peak;
        if new_level != current.level {
            moved.level = new_level;
            moved.level_changed_at = Some(stamp);
        }
        if moved == current {
            return Ok(None);
        }
        self.skills.update_skill(user, topic.id, &moved).await?;
        Ok((new_level != current.level).then(|| LevelChange {
            skill_key: skill.key.clone(),
            from: current.level,
            to: new_level,
        }))
    }

    /// Whether this is the first diagnosis of the skill: no other session
    /// that placed it. What counts is what was placed, not what was asked: a
    /// chat diagnostic that finished with the skill still under evaluation (its
    /// question pending), or that never reached it, measured nothing. So a chat
    /// session counts when it finished and the skill is placed by its slots (a
    /// slot graded later places it, and then it counts); a lesson one, when
    /// the lesson was completed. An abandoned session placed nothing.
    async fn is_first_diagnosis(
        &self,
        user: UserId,
        topic: &Topic,
        skill: &SkillKey,
        history: &[EvidenceRecord],
        session: &TutorSession,
    ) -> Result<bool, AppError> {
        let mut seen = Vec::new();
        for record in history
            .iter()
            .filter(|r| r.evidence.source == EvidenceSource::Diagnostic)
        {
            let Some(other) = record.evidence.session else {
                continue;
            };
            if other.id == session.id.as_uuid() || seen.contains(&other.id) {
                continue;
            }
            seen.push(other.id);
            let placed = match other.kind {
                SessionKind::Chat => {
                    let found = self
                        .sessions
                        .get_session(user, domain::TutorSessionId::new(other.id))
                        .await?;
                    match found {
                        Some(s) if s.status == TutorSessionStatus::Finished => {
                            let (skills, _) = self.branch(user, topic, &s).await?;
                            let slots = self.sessions.slots(user, s.id).await?;
                            matches!(
                                diagnostic_placement(&skills, &slots, skill),
                                Placement::Placed(_)
                            )
                        }
                        _ => false,
                    }
                }
                SessionKind::Lesson => self
                    .lessons
                    .get(user, LessonId::new(other.id))
                    .await?
                    .is_some_and(|l| l.lesson.status == LessonStatus::Completed),
                SessionKind::Review => false,
            };
            if placed {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
