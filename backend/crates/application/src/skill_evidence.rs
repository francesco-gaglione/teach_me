//! Evidence on skills and the level rules applied to it
//! (`docs/contracts/skills.md` §6-§7). The one place that turns an answer into
//! an evidence row, moves the level through `promote` and sets the recheck, so
//! the other writers (surprise checks, assessments) reuse it.

use std::sync::Arc;

use domain::lesson::{OpenAnswerProbe, OpenAnswerPurpose};
use domain::{
    Attempt, AttemptEvidence, AttemptId, Clock, Evidence, EvidenceId, EvidenceRecord,
    EvidenceRepository, EvidenceSource, EvidenceVerdict, ExerciseClass, IdGenerator, Lesson,
    LessonExercises, LessonId, Outcome, Probe, Recall, SessionKind, SessionRef, Skill, SkillBasis,
    SkillKey, SkillRepository, SkillStatus, Topic, UserId, promote, recall_for,
};
use domain::{ExerciseKind, TopicMode};
use time::{Duration, OffsetDateTime};

use crate::error::AppError;
use crate::time_util::now_millis;

/// How long after an explanation the skill is due for a surprise check
/// (`skills.md` §7.6).
pub const RECHECK_AFTER: Duration = Duration::hours(24);

/// Tries to decide and write one piece of evidence before giving up on a skill
/// that keeps changing under it.
const MAX_TRIES: usize = 3;

/// The skill changed under every try (`record`).
#[derive(Debug, thiserror::Error)]
#[error("the skill changed under {MAX_TRIES} tries in a row")]
struct Contended;

/// One answer to turn into evidence. The caller has decided that evidence is
/// due (source, recall, class); this type only carries the facts.
#[derive(Debug, Clone)]
pub struct NewEvidence {
    pub skill_key: SkillKey,
    pub source: EvidenceSource,
    pub verdict: EvidenceVerdict,
    pub recall: Recall,
    pub exercise_class: ExerciseClass,
    pub probe: Probe,
    pub session: SessionRef,
    pub lesson_id: Option<LessonId>,
    pub block_id: Option<String>,
    /// The idempotence key: a second record for the same attempt writes nothing.
    pub attempt_id: AttemptId,
    /// When the learner answered (the attempt's `answered_at`, so answers
    /// given offline on different days keep their days). A row written later
    /// (a retry, the sweep at completion) still carries this time, because
    /// "passes a day apart" (`skills.md` §7.1) reads it. The client's clock is
    /// not trusted beyond the lesson: never before the lesson was created,
    /// never later than the recording time.
    pub answered_at: OffsetDateTime,
    /// The answer explained the skill (fourth socratic error): sets the recheck.
    pub explained: bool,
}

pub struct SkillEvidence {
    skills: Arc<dyn SkillRepository>,
    evidence: Arc<dyn EvidenceRepository>,
    clock: Arc<dyn Clock>,
    ids: Arc<dyn IdGenerator>,
}

impl SkillEvidence {
    #[must_use]
    pub fn new(
        skills: Arc<dyn SkillRepository>,
        evidence: Arc<dyn EvidenceRepository>,
        clock: Arc<dyn Clock>,
        ids: Arc<dyn IdGenerator>,
    ) -> Self {
        Self {
            skills,
            evidence,
            clock,
            ids,
        }
    }

    /// Writes the evidence and applies the level rules in one atomic step.
    /// `Ok(false)` when nothing was written: the key is not an active skill
    /// of the topic, or the attempt already has its evidence.
    ///
    /// The decision is computed from a snapshot of the skill and its history;
    /// the store applies it only if that snapshot is still current. When
    /// another writer got there first the decision is taken again, up to
    /// `MAX_TRIES` times.
    pub async fn record(
        &self,
        user: UserId,
        topic: &Topic,
        new: NewEvidence,
    ) -> Result<bool, AppError> {
        for _ in 0..MAX_TRIES {
            match self.try_record(user, topic, &new).await? {
                Some(AttemptEvidence::Written) => return Ok(true),
                Some(AttemptEvidence::AlreadyRecorded) | None => return Ok(false),
                Some(AttemptEvidence::Stale) => {}
            }
        }
        Err(AppError::Storage(Box::new(Contended)))
    }

    /// One read-decide-write round; `None` when no evidence is due.
    async fn try_record(
        &self,
        user: UserId,
        topic: &Topic,
        new: &NewEvidence,
    ) -> Result<Option<AttemptEvidence>, AppError> {
        let branches = self.skills.branches(user, topic.id).await?;
        let Some(skill) = branches
            .iter()
            .flat_map(|b| b.skills.iter())
            .find(|s| s.key == new.skill_key && s.status == SkillStatus::Active)
        else {
            return Ok(None);
        };
        let now = now_millis(self.clock.as_ref());
        let Some(evidence) = Evidence::new(
            new.source,
            new.verdict,
            new.recall,
            new.exercise_class,
            new.probe,
            Some(new.session),
            // A client clock ahead of ours cannot put evidence in the future.
            new.answered_at.min(now),
        ) else {
            return Ok(None);
        };
        let mut history: Vec<Evidence> = self
            .evidence
            .list_for_skill(user, topic.id, &new.skill_key)
            .await?
            .into_iter()
            .map(|r| r.evidence)
            .collect();
        let basis = SkillBasis::of(skill, history.len());
        history.push(evidence.clone());
        // Neutral evidence passes through `promote` too: it counts for nothing
        // there, so the level stays.
        let promotion = promote(
            skill.level,
            topic.target_level.level(),
            skill.level_changed_at,
            &history,
        );
        let mut moved: Skill = skill.clone();
        if promotion.level > skill.level {
            moved.level = promotion.level;
            moved.peak_level = moved.peak_level.max(promotion.level);
            moved.level_changed_at = promotion.reached_at;
        }
        if new.explained {
            // An earlier recheck is kept: it is already waiting.
            let due = now + RECHECK_AFTER;
            moved.recheck_due_at = Some(skill.recheck_due_at.map_or(due, |old| old.min(due)));
        }
        let record = EvidenceRecord {
            id: EvidenceId::new(self.ids.new_id()),
            topic_id: topic.id,
            skill_key: new.skill_key.clone(),
            evidence,
            lesson_id: new.lesson_id,
            block_id: new.block_id.clone(),
            attempt_id: Some(new.attempt_id),
            slot_id: None,
            card_id: None,
            level_before: skill.level,
            level_after: moved.level,
        };
        Ok(Some(
            self.evidence
                .insert_for_attempt(user, &record, &basis, &moved)
                .await?,
        ))
    }

    /// Evidence for the graded attempts of a lesson (`skills.md` §6, "When
    /// lesson attempts write evidence").
    ///
    /// `attempts` is the whole lesson in order: what came before an attempt
    /// decides whether it is guided. `only` limits the writes to those
    /// attempts (`None`: every graded one; an attempt that already has its row
    /// writes nothing either way).
    ///
    /// The grades are already stored when this runs, so a failure here is
    /// logged (once per call, with the number of rows that failed) and
    /// skipped, never returned: the learner keeps the grade. The lesson
    /// completion runs this again over every attempt, which writes the rows a
    /// failure left out, stamped with the time the learner answered.
    pub async fn record_lesson_attempts(
        &self,
        user: UserId,
        topic: &Topic,
        lesson: &Lesson,
        exercises: &LessonExercises,
        attempts: &[Attempt],
        only: Option<&[AttemptId]>,
    ) {
        let mut failed = 0_usize;
        let mut last_error = None;
        for (i, attempt) in attempts.iter().enumerate() {
            if only.is_some_and(|ids| !ids.contains(&attempt.id)) {
                continue;
            }
            let Some(new) = lesson_evidence(lesson, exercises, attempts, i) else {
                continue;
            };
            if let Err(e) = self.record(user, topic, new).await {
                failed += 1;
                last_error = Some(e);
            }
        }
        if let Some(e) = last_error {
            tracing::error!(lesson = %lesson.id, failed, last_error = %e, "skill evidence not written");
        }
    }
}

/// The evidence `attempts[index]` is due, if any.
fn lesson_evidence(
    lesson: &Lesson,
    exercises: &LessonExercises,
    attempts: &[Attempt],
    index: usize,
) -> Option<NewEvidence> {
    let attempt = &attempts[index];
    let exercise = exercises.get(&attempt.block_id)?;
    // Diagnostic, assessment, surprise-check and integrated blocks follow
    // their own rules (§7.4, §7.7, §7.8).
    if exercise.purpose != OpenAnswerPurpose::Practice {
        return None;
    }
    let skill_key = exercise.skill.clone()?;
    let exercise_class = ExerciseClass::of_exercise(exercise.kind)?;
    let verdict = match attempt.outcome {
        Outcome::Correct => EvidenceVerdict::Correct,
        Outcome::Partial => EvidenceVerdict::Partial,
        Outcome::Incorrect => EvidenceVerdict::Incorrect,
        Outcome::Pending => return None,
    };
    let source = if exercise.kind == ExerciseKind::OpenAnswer
        && attempt.attempt_number >= 2
        && lesson.tutoring_mode == TopicMode::Socratic
    {
        EvidenceSource::FollowUp
    } else {
        EvidenceSource::Exercise
    };
    let explained_before = attempts[..index].iter().any(|a| {
        a.grade.as_ref().is_some_and(|g| g.explained)
            && exercises.get(&a.block_id).and_then(|e| e.skill.as_ref()) == Some(&skill_key)
    });
    let probe = match (exercise.kind, exercise.probe) {
        (ExerciseKind::OpenAnswer, OpenAnswerProbe::EdgeCase) => Probe::EdgeCase,
        (ExerciseKind::OpenAnswer, OpenAnswerProbe::TeachBack) => Probe::TeachBack,
        _ => Probe::Standard,
    };
    Some(NewEvidence {
        skill_key,
        source,
        verdict,
        recall: recall_for(source, attempt.attempt_number, explained_before),
        exercise_class,
        probe,
        session: SessionRef {
            kind: SessionKind::Lesson,
            id: lesson.id.as_uuid(),
        },
        lesson_id: Some(lesson.id),
        block_id: Some(attempt.block_id.clone()),
        attempt_id: attempt.id,
        // A client clock cannot date an answer before its lesson existed.
        answered_at: attempt.answered_at.max(lesson.created_at),
        explained: attempt.grade.as_ref().is_some_and(|g| g.explained),
    })
}
