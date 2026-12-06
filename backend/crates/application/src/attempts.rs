//! Recording what the learner answered (`docs/contracts/lessons.md` §5).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use domain::{
    Answer, Attempt, AttemptId, AttemptRepository, AttemptRuleError, Clock, ContentLanguage,
    Exercise, ExerciseKind, Grade, IdGenerator, IssueKind, Lesson, LessonExercises, LessonId,
    LessonRepository, Outcome, RepositoryError, Secret, Topic, TopicRepository, UserId,
    derive_flashcard_outcome,
};
use serde_json::Value;

use crate::grader::{EarlierAttempt, GraderMode};
use domain::TopicMode;
use domain::lesson::OpenAnswerPurpose;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::error::{AppError, ConflictReason, FieldIssue};
use crate::grader::Grader;
use crate::llm_keys::{LlmKeys, with_key};
use crate::skill_evidence::SkillEvidence;
use crate::time_util::now_millis;

/// Most attempts in one request (`lessons.md` §5).
pub const MAX_ATTEMPTS_PER_REQUEST: usize = 50;

pub struct AttemptService {
    lessons: Arc<dyn LessonRepository>,
    topics: Arc<dyn TopicRepository>,
    attempts: Arc<dyn AttemptRepository>,
    grader: Arc<Grader>,
    keys: Arc<LlmKeys>,
    clock: Arc<dyn Clock>,
    ids: Arc<dyn IdGenerator>,
    grader_timeout: Duration,
    /// Skill evidence from the graded attempts; `None` is the feature off.
    evidence: Option<Arc<SkillEvidence>>,
}

/// One validated item of the request.
struct Item {
    exercise: Exercise,
    number: u8,
    answer: Answer,
    /// Reported by the app or derived from a flashcard rating; `None` for an
    /// `open_answer`.
    outcome: Option<Outcome>,
    answered_at: OffsetDateTime,
}

fn issue(i: usize, field: &str, kind: IssueKind) -> FieldIssue {
    FieldIssue::new(format!("attempts[{i}].{field}"), kind)
}

impl AttemptService {
    #[must_use]
    #[allow(clippy::too_many_arguments)] // composition-root constructor: one port each
    pub fn new(
        lessons: Arc<dyn LessonRepository>,
        topics: Arc<dyn TopicRepository>,
        attempts: Arc<dyn AttemptRepository>,
        grader: Arc<Grader>,
        keys: Arc<LlmKeys>,
        clock: Arc<dyn Clock>,
        ids: Arc<dyn IdGenerator>,
        grader_timeout: Duration,
    ) -> Self {
        Self {
            lessons,
            topics,
            attempts,
            grader,
            keys,
            clock,
            ids,
            grader_timeout,
            evidence: None,
        }
    }

    /// Writes skill evidence for every attempt that gets its verdict here.
    #[must_use]
    pub fn with_evidence(mut self, evidence: Arc<SkillEvidence>) -> Self {
        self.evidence = Some(evidence);
        self
    }

    /// Records a batch (`body` is the request's JSON) and returns the attempts
    /// as stored, in the order of the request.
    #[allow(clippy::too_many_lines)] // load, validate, grade, store, in that order
    pub async fn record(
        &self,
        user: UserId,
        lesson_id: LessonId,
        body: &Value,
    ) -> Result<Vec<Attempt>, AppError> {
        let stored = self
            .lessons
            .get(user, lesson_id)
            .await?
            .ok_or(AppError::NotFound)?;
        let lesson = stored.lesson;
        // Open answers are graded in the language of the topic.
        let topic = self
            .topics
            .get(user, lesson.topic_id)
            .await?
            .ok_or(AppError::NotFound)?;
        let language = topic.language;
        // A missing or unreadable key never fails the request: the open
        // answers stay `pending`, as for any other Grader failure
        // (`users.md` §3).
        // Over the daily token budget the grader is simply not called.
        let llm_key = if self.keys.check_budget(user).await.is_ok() {
            self.keys.for_user(user).await.ok()
        } else {
            None
        };
        if lesson.is_completed() {
            return Err(AppError::Conflict(ConflictReason::LessonCompleted));
        }
        let exercises = LessonExercises::from_document(&stored.document);
        let existing = self.attempts.list(lesson_id).await?;
        let items = parse_items(body, &exercises, &existing, lesson.tutoring_mode)?;

        let started = tokio::time::Instant::now();
        let now = now_millis(self.clock.as_ref());
        let key = |it: &Item| (it.exercise.id.clone(), it.number);
        let stored_by_key: HashMap<(String, u8), &Attempt> = existing
            .iter()
            .map(|a| ((a.block_id.clone(), a.attempt_number), a))
            .collect();

        // New attempts, with the open answer graded before it is stored.
        let mut fresh: Vec<Attempt> = Vec::new();
        let mut retry: Option<&Attempt> = None;
        for it in &items {
            let k = key(it);
            if let Some(old) = stored_by_key.get(&k) {
                if old.outcome == Outcome::Pending {
                    retry = Some(old);
                }
                continue;
            }
            if fresh
                .iter()
                .any(|a| (a.block_id.clone(), a.attempt_number) == k)
            {
                continue; // the same pair twice in one request: the first wins
            }
            let mut attempt = Attempt {
                id: AttemptId::new(self.ids.new_id()),
                lesson_id,
                block_id: it.exercise.id.clone(),
                kind: it.exercise.kind,
                attempt_number: it.number,
                answer: it.answer.clone(),
                outcome: it.outcome.unwrap_or(Outcome::Pending),
                grade: None,
                answered_at: it.answered_at,
                created_at: now,
            };
            if it.exercise.kind == ExerciseKind::OpenAnswer
                && !deferred(&lesson, &it.exercise)
                && let Some(grade) = self
                    .grade(
                        user,
                        llm_key.as_ref(),
                        &lesson,
                        &it.exercise,
                        &it.answer,
                        &grader_mode(&lesson, &it.exercise, it.number, &existing),
                        language,
                        started,
                    )
                    .await
            {
                attempt.outcome = grade.verdict.outcome();
                attempt.grade = Some(grade);
            }
            fresh.push(attempt);
        }

        let mut saved: HashMap<(String, u8), Attempt> = HashMap::new();
        if !fresh.is_empty() {
            let stored = match self.attempts.record(lesson_id, &fresh).await {
                Ok(stored) => stored,
                Err(RepositoryError::Conflict) => {
                    return Err(AppError::Conflict(ConflictReason::LessonCompleted));
                }
                // The first attempt changed while the request was being
                // handled: the second one is not acceptable any more.
                Err(RepositoryError::RuleViolated) => {
                    let wanted: Vec<(usize, &str, u8)> = items
                        .iter()
                        .enumerate()
                        .map(|(i, it)| (i, it.exercise.id.as_str(), it.number))
                        .collect();
                    return Err(race_refusal(&wanted, &self.attempts.list(lesson_id).await?));
                }
                Err(other) => return Err(other.into()),
            };
            for a in stored {
                saved.insert((a.block_id.clone(), a.attempt_number), a);
            }
        }
        // A pending answer sent again is judged again (`lessons.md` §5.1).
        if let Some(old) = retry {
            let exercise = exercises.get(&old.block_id);
            // A diagnostic answer is only graded by the completion job.
            if let (Some(exercise), Answer::Text(text)) = (exercise, &old.answer)
                && !deferred(&lesson, exercise)
                && let Some(grade) = self
                    .grade(
                        user,
                        llm_key.as_ref(),
                        &lesson,
                        exercise,
                        &Answer::Text(text.clone()),
                        &grader_mode(&lesson, exercise, old.attempt_number, &existing),
                        language,
                        started,
                    )
                    .await
            {
                let updated = self.attempts.set_grade(old.id, &grade).await?;
                saved.insert((updated.block_id.clone(), updated.attempt_number), updated);
            }
        }

        self.write_evidence(user, &topic, &lesson, &exercises, &existing, &fresh, &saved)
            .await;

        Ok(items
            .iter()
            .filter_map(|it| {
                let k = key(it);
                saved
                    .get(&k)
                    .or_else(|| stored_by_key.get(&k).copied())
                    .cloned()
            })
            .collect())
    }

    /// Skill evidence for the attempts that now have a verdict. The grades
    /// are stored by now: a failure is logged inside and never fails the
    /// request. A pending attempt writes nothing; an attempt that already has
    /// its row writes nothing (the store refuses a second one).
    #[allow(clippy::too_many_arguments)] // the pieces of one request, read-only
    async fn write_evidence(
        &self,
        user: UserId,
        topic: &Topic,
        lesson: &Lesson,
        exercises: &LessonExercises,
        existing: &[Attempt],
        fresh: &[Attempt],
        saved: &HashMap<(String, u8), Attempt>,
    ) {
        let Some(evidence) = &self.evidence else {
            return;
        };
        let at = |a: &Attempt| (a.block_id.clone(), a.attempt_number);
        // The lesson as stored now, in order: what came before an attempt
        // decides whether it is guided. New attempts go last, in request order.
        let all: Vec<Attempt> = existing
            .iter()
            .map(|a| saved.get(&at(a)).unwrap_or(a).clone())
            .chain(
                fresh
                    .iter()
                    .filter(|a| !existing.iter().any(|e| at(e) == at(a)))
                    .filter_map(|a| saved.get(&at(a)).cloned()),
            )
            .collect();
        let touched: Vec<AttemptId> = saved.values().map(|a| a.id).collect();
        evidence
            .record_lesson_attempts(user, topic, lesson, exercises, &all, Some(&touched))
            .await;
    }

    /// Grades within what is left of the request's time; any failure leaves
    /// the attempt `pending`.
    #[allow(clippy::too_many_arguments)] // one call site pair; a struct would only rename them
    async fn grade(
        &self,
        user: UserId,
        key: Option<&Secret>,
        lesson: &Lesson,
        exercise: &Exercise,
        answer: &Answer,
        mode: &GraderMode,
        language: ContentLanguage,
        started: tokio::time::Instant,
    ) -> Option<Grade> {
        let Answer::Text(text) = answer else {
            return None;
        };
        let key = key?.clone();
        let left = self.grader_timeout.saturating_sub(started.elapsed());
        match tokio::time::timeout(
            left,
            with_key(
                user,
                key,
                self.grader.grade(lesson, exercise, text, language, mode),
            ),
        )
        .await
        {
            Ok(Ok(graded)) => Some(graded.grade),
            Ok(Err(e)) => {
                tracing::warn!(lesson = %lesson.id, block = exercise.id, error = %grade_error_kind(&e), "grading failed; the answer stays pending");
                None
            }
            Err(_) => {
                tracing::warn!(lesson = %lesson.id, block = exercise.id, "grading timed out; the answer stays pending");
                None
            }
        }
    }
}

/// The refusal for a request that passed validation but lost a race: attempt
/// N was stored while N-1 was still unsettled. `wanted` is the request as
/// (index, block, number); `stored` the attempts as they are now. A pending
/// N-1 is the retryable 409 of `lessons.md` §5.1; anything else (N-1 missing
/// or answered correctly in the meantime) is out of order.
fn race_refusal(wanted: &[(usize, &str, u8)], stored: &[Attempt]) -> AppError {
    let second = wanted.iter().find(|(_, _, n)| *n > 1);
    let pending = second.is_some_and(|(_, block, n)| {
        stored.iter().any(|a| {
            a.block_id == *block && a.attempt_number == n - 1 && a.outcome == Outcome::Pending
        })
    });
    if pending {
        return AppError::Conflict(ConflictReason::AttemptPending);
    }
    let at = second.map_or(0, |(i, _, _)| *i);
    AppError::InvalidFields(vec![issue(at, "attempt_number", IssueKind::OutOfOrder)])
}

#[allow(clippy::too_many_lines)] // a flat sequence of independent checks; helpers would only hide the order
fn parse_items(
    body: &Value,
    exercises: &LessonExercises,
    existing: &[Attempt],
    mode: TopicMode,
) -> Result<Vec<Item>, AppError> {
    let invalid = |field: &str, kind| AppError::InvalidFields(vec![FieldIssue::new(field, kind)]);
    let list = body
        .get("attempts")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("attempts", IssueKind::Invalid))?;
    if list.is_empty() {
        return Err(invalid("attempts", IssueKind::Empty));
    }
    if list.len() > MAX_ATTEMPTS_PER_REQUEST {
        return Err(invalid("attempts", IssueKind::TooLong));
    }

    let mut problems = Vec::new();
    let mut items: Vec<Item> = Vec::new();
    let mut open_answers = 0;
    // A 409 only matters when nothing else is wrong with the request.
    let mut previous_pending = false;
    for (i, raw) in list.iter().enumerate() {
        let Some(exercise) = raw
            .get("block_id")
            .and_then(Value::as_str)
            .and_then(|id| exercises.get(id))
        else {
            problems.push(issue(i, "block_id", IssueKind::NotFound));
            continue;
        };
        let before = problems.len();

        let number = raw
            .get("attempt_number")
            .and_then(Value::as_u64)
            .and_then(|n| u8::try_from(n).ok());
        if number.is_none() {
            problems.push(issue(i, "attempt_number", IssueKind::Invalid));
        }
        let answer = match exercise.parse_answer(raw.get("answer").unwrap_or(&Value::Null)) {
            Ok(a) => Some(a),
            Err(kind) => {
                problems.push(issue(i, "answer", kind));
                None
            }
        };
        let reported = raw.get("outcome").filter(|v| !v.is_null());
        let outcome = match (exercise.kind, reported) {
            (ExerciseKind::Flashcard | ExerciseKind::OpenAnswer, Some(_)) => {
                problems.push(issue(i, "outcome", IssueKind::Invalid));
                None
            }
            (k, None) if k.corrected_by_app() => {
                problems.push(issue(i, "outcome", IssueKind::Empty));
                None
            }
            (k, Some(v)) if k.corrected_by_app() => {
                let parsed = v.as_str().and_then(|s| Outcome::parse_reported(k, s));
                if parsed.is_none() {
                    problems.push(issue(i, "outcome", IssueKind::Invalid));
                }
                parsed
            }
            (ExerciseKind::Flashcard, None) => match &answer {
                Some(Answer::Rating(r)) => Some(derive_flashcard_outcome(*r)),
                _ => None,
            },
            _ => None,
        };
        let answered_at = raw
            .get("answered_at")
            .and_then(Value::as_str)
            .and_then(|s| OffsetDateTime::parse(s, &Rfc3339).ok());
        if answered_at.is_none() {
            problems.push(issue(i, "answered_at", IssueKind::Invalid));
        }
        if exercise.kind == ExerciseKind::OpenAnswer {
            open_answers += 1;
            if open_answers > 1 {
                problems.push(issue(i, "block_id", IssueKind::Invalid));
            }
        }

        if problems.len() == before
            && let (Some(number), Some(answer), Some(answered_at)) = (number, answer, answered_at)
        {
            // The rule of attempt N looks at attempt N-1, stored earlier or
            // sent earlier in this very request.
            let known = |n: u8| {
                existing
                    .iter()
                    .find(|a| a.block_id == exercise.id && a.attempt_number == n)
                    .map(|a| a.outcome)
                    .or_else(|| {
                        items
                            .iter()
                            .find(|it| it.exercise.id == exercise.id && it.number == n)
                            .and_then(|it| it.outcome)
                    })
            };
            let already_stored = existing
                .iter()
                .any(|a| a.block_id == exercise.id && a.attempt_number == number);
            if !already_stored {
                let max = Attempt::max_attempts(exercise.kind, exercise.purpose, mode);
                let rule = Attempt::check_number(max, number, known(number.saturating_sub(1)));
                let refused = match rule {
                    Ok(()) => None,
                    Err(AttemptRuleError::OutOfRange) => Some(IssueKind::Invalid),
                    Err(AttemptRuleError::Limit) => Some(IssueKind::AttemptLimit),
                    Err(AttemptRuleError::OutOfOrder) => Some(IssueKind::OutOfOrder),
                    Err(AttemptRuleError::PreviousPending) => {
                        previous_pending = true;
                        continue;
                    }
                };
                if let Some(kind) = refused {
                    problems.push(issue(i, "attempt_number", kind));
                    continue;
                }
            }
            items.push(Item {
                exercise: exercise.clone(),
                number,
                answer,
                outcome,
                answered_at,
            });
        }
    }
    if !problems.is_empty() {
        Err(AppError::InvalidFields(problems))
    } else if previous_pending {
        Err(AppError::Conflict(ConflictReason::AttemptPending))
    } else {
        Ok(items)
    }
}

/// Answers left for the completion job (`lessons.md` §5.1): every one in a
/// diagnostic lesson, and any diagnostic-purpose question elsewhere. The
/// diagnostic kind admits only `open_answer` blocks (`sdui.md` §11.4), so no
/// app-corrected exercise has an outcome to hide there.
fn deferred(lesson: &Lesson, exercise: &Exercise) -> bool {
    lesson.kind == domain::LessonKind::Diagnostic
        || exercise.purpose == OpenAnswerPurpose::Diagnostic
}

/// The mode a purpose other than `practice` fixes (one attempt, no follow-up,
/// whatever the lesson's mode); `None` for `practice` and `diagnostic`. The
/// completion job uses it too, so a pending attempt is judged as it would have
/// been in the request.
pub(crate) fn purpose_mode(exercise: &Exercise) -> Option<GraderMode> {
    match exercise.purpose {
        // Without points the Grader refuses (`InvalidMode`): the Validator
        // forbids it, and a clear error beats a silent fallback to Standard.
        OpenAnswerPurpose::Integrated => Some(GraderMode::Integrated {
            points: exercise.rubric_points.clone().unwrap_or_default(),
        }),
        OpenAnswerPurpose::Assessment | OpenAnswerPurpose::SurpriseCheck => {
            Some(GraderMode::Strict)
        }
        OpenAnswerPurpose::Practice | OpenAnswerPurpose::Diagnostic => None,
    }
}

/// How the Grader judges attempt `number` of `exercise`: with the follow-up
/// loop and the earlier attempts only for a socratic practice question, in the
/// lesson's own mode.
fn grader_mode(
    lesson: &Lesson,
    exercise: &Exercise,
    number: u8,
    existing: &[Attempt],
) -> GraderMode {
    if let Some(mode) = purpose_mode(exercise) {
        return mode;
    }
    let socratic_practice = exercise.kind == ExerciseKind::OpenAnswer
        && lesson.tutoring_mode == TopicMode::Socratic
        && exercise.purpose == OpenAnswerPurpose::Practice;
    if !socratic_practice {
        return GraderMode::Standard;
    }
    // `list` is ordered by time: the Grader reads them oldest first.
    let mut earlier: Vec<&Attempt> = existing
        .iter()
        .filter(|a| a.block_id == exercise.id && a.attempt_number < number)
        .collect();
    earlier.sort_by_key(|a| a.attempt_number);
    GraderMode::SocraticPractice {
        earlier: earlier
            .into_iter()
            .filter_map(|a| match &a.answer {
                Answer::Text(text) => Some(EarlierAttempt {
                    answer: text.clone(),
                    follow_up: a
                        .grade
                        .as_ref()
                        .and_then(|g| g.follow_up.as_ref())
                        .map(|f| f.question.clone()),
                }),
                _ => None,
            })
            .collect(),
    }
}

/// Which grading failure it was, without the text the model produced: that
/// can quote the student's answer.
fn grade_error_kind(error: &crate::grader::GradeError) -> &'static str {
    use crate::grader::GradeError;
    match error {
        GradeError::CallFailed(code) => code,
        GradeError::Unusable(_) => "unusable answer",
        GradeError::NoRubric => "no rubric",
        GradeError::InvalidMode(_) => "invalid mode",
        GradeError::Prompt(_) => "prompt template",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::LessonId;
    use uuid::Uuid;

    fn stored(block: &str, number: u8, outcome: Outcome) -> Attempt {
        Attempt {
            id: AttemptId::new(Uuid::from_u128(u128::from(number))),
            lesson_id: LessonId::new(Uuid::from_u128(1)),
            block_id: block.into(),
            kind: ExerciseKind::OpenAnswer,
            attempt_number: number,
            answer: Answer::Text("x".into()),
            outcome,
            grade: None,
            answered_at: OffsetDateTime::UNIX_EPOCH,
            created_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    fn fields(e: &AppError) -> Vec<(String, &'static str)> {
        match e {
            AppError::InvalidFields(v) => v
                .iter()
                .map(|i| (i.field.clone(), i.issue.as_str()))
                .collect(),
            other => panic!("expected field issues, got {other:?}"),
        }
    }

    #[test]
    fn a_race_on_a_pending_previous_attempt_is_a_409() {
        let e = race_refusal(&[(0, "oa1", 2)], &[stored("oa1", 1, Outcome::Pending)]);
        assert!(matches!(
            e,
            AppError::Conflict(ConflictReason::AttemptPending)
        ));
    }

    #[test]
    fn a_race_on_a_settled_or_missing_previous_attempt_is_out_of_order() {
        let at = |i: usize| (format!("attempts[{i}].attempt_number"), "out_of_order");
        // Answered correctly in the meantime.
        let e = race_refusal(&[(1, "oa1", 2)], &[stored("oa1", 1, Outcome::Correct)]);
        assert_eq!(fields(&e), [at(1)]);
        // Gone, or pending on another block only.
        let e = race_refusal(&[(0, "oa1", 3)], &[stored("oa1", 1, Outcome::Pending)]);
        assert_eq!(fields(&e), [at(0)]);
        let e = race_refusal(&[(0, "oa1", 2)], &[stored("other", 1, Outcome::Pending)]);
        assert_eq!(fields(&e), [at(0)]);
    }
}
