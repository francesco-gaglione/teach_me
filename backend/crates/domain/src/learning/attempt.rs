use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde_json::{Value, json};
use time::OffsetDateTime;

use super::UnknownLearningValue;
use super::exercise::ExerciseKind;
use crate::ids::{AttemptId, LessonId};
use crate::lesson::OpenAnswerPurpose;
use crate::topic::TopicMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Correct,
    Partial,
    Incorrect,
    /// An `open_answer` the Grader has not judged yet.
    Pending,
}

impl Outcome {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Correct => "correct",
            Self::Partial => "partial",
            Self::Incorrect => "incorrect",
            Self::Pending => "pending",
        }
    }

    /// An outcome the app may report for a locally corrected exercise.
    #[must_use]
    pub fn parse_reported(kind: ExerciseKind, raw: &str) -> Option<Self> {
        match raw {
            "correct" => Some(Self::Correct),
            "incorrect" => Some(Self::Incorrect),
            "partial" if kind.allows_partial() => Some(Self::Partial),
            _ => None,
        }
    }
}

impl FromStr for Outcome {
    type Err = UnknownLearningValue;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "correct" => Ok(Self::Correct),
            "partial" => Ok(Self::Partial),
            "incorrect" => Ok(Self::Incorrect),
            "pending" => Ok(Self::Pending),
            other => Err(UnknownLearningValue(other.to_owned())),
        }
    }
}

/// What the Grader decided: an [`Outcome`] that cannot be `pending`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Correct,
    Partial,
    Incorrect,
}

impl Verdict {
    #[must_use]
    pub const fn outcome(self) -> Outcome {
        match self {
            Self::Correct => Outcome::Correct,
            Self::Partial => Outcome::Partial,
            Self::Incorrect => Outcome::Incorrect,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.outcome().as_str()
    }
}

impl FromStr for Verdict {
    type Err = UnknownLearningValue;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "correct" => Ok(Self::Correct),
            "partial" => Ok(Self::Partial),
            "incorrect" => Ok(Self::Incorrect),
            other => Err(UnknownLearningValue(other.to_owned())),
        }
    }
}

pub const FEEDBACK_MAX_CHARS: usize = 800;
pub const MISCONCEPTION_MAX_CHARS: usize = 300;

/// The narrower question the Grader asks after a failed socratic practice
/// attempt; `number` is the attempt it follows (1 to 3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FollowUp {
    pub number: u8,
    pub question: String,
}

/// The Grader's judgement of an `open_answer`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grade {
    pub verdict: Verdict,
    /// Inline markdown, addressed to the learner.
    pub feedback: String,
    /// The wrong belief the answer reveals, in the third person.
    pub misconception: Option<String>,
    /// Socratic practice only, after a failed attempt before the last one.
    pub follow_up: Option<FollowUp>,
    /// The fourth failed socratic attempt: the feedback is the explanation.
    pub explained: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rating {
    Again,
    Hard,
    Good,
    Easy,
}

impl Rating {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Again => "again",
            Self::Hard => "hard",
            Self::Good => "good",
            Self::Easy => "easy",
        }
    }
}

impl FromStr for Rating {
    type Err = UnknownLearningValue;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "again" => Ok(Self::Again),
            "hard" => Ok(Self::Hard),
            "good" => Ok(Self::Good),
            "easy" => Ok(Self::Easy),
            other => Err(UnknownLearningValue(other.to_owned())),
        }
    }
}

/// A flashcard has no correction: its outcome is the learner's own rating.
#[must_use]
pub const fn derive_flashcard_outcome(rating: Rating) -> Outcome {
    match rating {
        Rating::Again => Outcome::Incorrect,
        Rating::Hard => Outcome::Partial,
        Rating::Good | Rating::Easy => Outcome::Correct,
    }
}

/// An answer, in the shape of its exercise (`lessons.md` §2.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Option(String),
    Options(Vec<String>),
    Blanks(BTreeMap<String, String>),
    Steps(Vec<String>),
    Rating(Rating),
    Text(String),
}

impl Answer {
    #[must_use]
    pub fn to_json(&self) -> Value {
        match self {
            Self::Option(o) => json!({ "option": o }),
            Self::Options(o) => json!({ "options": o }),
            Self::Blanks(b) => json!({ "blanks": b }),
            Self::Steps(s) => json!({ "steps": s }),
            Self::Rating(r) => json!({ "rating": r.as_str() }),
            Self::Text(t) => json!({ "text": t }),
        }
    }

    /// Reads a stored answer back. Stored answers were checked on the way in,
    /// so only the shape is verified here.
    #[must_use]
    pub fn from_json(kind: ExerciseKind, value: &Value) -> Option<Self> {
        let strings = |v: &Value| -> Option<Vec<String>> {
            v.as_array()?
                .iter()
                .map(|s| s.as_str().map(str::to_owned))
                .collect()
        };
        match kind {
            ExerciseKind::QuizSingle => Some(Self::Option(value.get("option")?.as_str()?.into())),
            ExerciseKind::QuizMulti => Some(Self::Options(strings(value.get("options")?)?)),
            ExerciseKind::FillBlank => Some(Self::Blanks(
                value
                    .get("blanks")?
                    .as_object()?
                    .iter()
                    .map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                    .collect::<Option<_>>()?,
            )),
            ExerciseKind::OrderSteps => Some(Self::Steps(strings(value.get("steps")?)?)),
            ExerciseKind::Flashcard => value
                .get("rating")?
                .as_str()?
                .parse()
                .ok()
                .map(Self::Rating),
            ExerciseKind::OpenAnswer => Some(Self::Text(value.get("text")?.as_str()?.into())),
        }
    }
}

/// Why an attempt number is not acceptable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AttemptRuleError {
    #[error("attempt numbers start at 1")]
    OutOfRange,
    #[error("over the attempts this exercise allows")]
    Limit,
    #[error("the previous attempt is missing or already correct")]
    OutOfOrder,
    /// Not a validation failure: the previous answer is still being graded.
    #[error("the previous attempt is still pending")]
    PreviousPending,
}

/// Attempts of a socratic practice question: three follow-ups, then the explanation.
pub const SOCRATIC_MAX_ATTEMPTS: u8 = 4;

/// The answer to one exercise of a lesson.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attempt {
    pub id: AttemptId,
    pub lesson_id: LessonId,
    pub block_id: String,
    pub kind: ExerciseKind,
    /// 1, 2 for the optional retry, up to 4 for a socratic practice question.
    pub attempt_number: u8,
    pub answer: Answer,
    pub outcome: Outcome,
    /// `open_answer` only, once graded.
    pub grade: Option<Grade>,
    /// When the learner answered (the app's clock).
    pub answered_at: OffsetDateTime,
    pub created_at: OffsetDateTime,
}

impl Attempt {
    /// A passed attempt counts as evidence of learning (`lessons.md` §6.3).
    #[must_use]
    pub fn is_passed(&self) -> bool {
        self.outcome == Outcome::Correct
    }

    /// How many attempts a block takes (`lessons.md` §2, §5). `mode` is the
    /// lesson's own snapshot, never the topic's current one.
    #[must_use]
    pub const fn max_attempts(
        kind: ExerciseKind,
        purpose: OpenAnswerPurpose,
        mode: TopicMode,
    ) -> u8 {
        match kind {
            ExerciseKind::OpenAnswer => {
                if matches!(mode, TopicMode::Socratic)
                    && matches!(purpose, OpenAnswerPurpose::Practice)
                {
                    SOCRATIC_MAX_ATTEMPTS
                } else {
                    1
                }
            }
            k if k.allows_second_attempt() => 2,
            _ => 1,
        }
    }

    /// Checks `number` against `max` ([`Attempt::max_attempts`]), given the
    /// outcome of attempt `number - 1` if it exists.
    pub fn check_number(
        max: u8,
        number: u8,
        previous: Option<Outcome>,
    ) -> Result<(), AttemptRuleError> {
        if number == 0 {
            return Err(AttemptRuleError::OutOfRange);
        }
        if number > max {
            return Err(AttemptRuleError::Limit);
        }
        if number == 1 {
            return Ok(());
        }
        match previous {
            Some(Outcome::Incorrect | Outcome::Partial) => Ok(()),
            Some(Outcome::Pending) => Err(AttemptRuleError::PreviousPending),
            Some(Outcome::Correct) | None => Err(AttemptRuleError::OutOfOrder),
        }
    }
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flashcard_ratings_map_to_outcomes() {
        assert_eq!(derive_flashcard_outcome(Rating::Again), Outcome::Incorrect);
        assert_eq!(derive_flashcard_outcome(Rating::Hard), Outcome::Partial);
        assert_eq!(derive_flashcard_outcome(Rating::Good), Outcome::Correct);
        assert_eq!(derive_flashcard_outcome(Rating::Easy), Outcome::Correct);
    }

    #[test]
    fn the_maximum_follows_kind_purpose_and_the_lessons_mode() {
        use OpenAnswerPurpose::{Assessment, Diagnostic, Integrated, Practice, SurpriseCheck};
        let max = Attempt::max_attempts;
        assert_eq!(
            max(ExerciseKind::OpenAnswer, Practice, TopicMode::Socratic),
            4
        );
        for p in [Diagnostic, Assessment, SurpriseCheck, Integrated] {
            assert_eq!(max(ExerciseKind::OpenAnswer, p, TopicMode::Socratic), 1);
        }
        assert_eq!(
            max(ExerciseKind::OpenAnswer, Practice, TopicMode::Standard),
            1
        );
        for k in [
            ExerciseKind::QuizMulti,
            ExerciseKind::FillBlank,
            ExerciseKind::OrderSteps,
        ] {
            assert_eq!(max(k, Practice, TopicMode::Socratic), 2);
            assert_eq!(max(k, Practice, TopicMode::Standard), 2);
        }
        for k in [ExerciseKind::QuizSingle, ExerciseKind::Flashcard] {
            assert_eq!(max(k, Practice, TopicMode::Socratic), 1);
        }
    }

    #[test]
    fn socratic_practice_takes_four_attempts_and_refuses_a_fifth() {
        let check = Attempt::check_number;
        assert_eq!(check(4, 1, None), Ok(()));
        for n in 2..=4 {
            assert_eq!(check(4, n, Some(Outcome::Incorrect)), Ok(()));
            assert_eq!(check(4, n, Some(Outcome::Partial)), Ok(()));
        }
        assert_eq!(
            check(4, 5, Some(Outcome::Incorrect)),
            Err(AttemptRuleError::Limit)
        );
    }

    #[test]
    fn the_next_attempt_needs_a_previous_one_that_failed() {
        let check = Attempt::check_number;
        assert_eq!(check(4, 3, None), Err(AttemptRuleError::OutOfOrder));
        assert_eq!(
            check(4, 2, Some(Outcome::Correct)),
            Err(AttemptRuleError::OutOfOrder)
        );
        assert_eq!(
            check(4, 2, Some(Outcome::Pending)),
            Err(AttemptRuleError::PreviousPending)
        );
        assert_eq!(check(4, 0, None), Err(AttemptRuleError::OutOfRange));
    }

    #[test]
    fn standard_rules_are_unchanged() {
        let check = Attempt::check_number;
        let quiz = Attempt::max_attempts(
            ExerciseKind::QuizMulti,
            OpenAnswerPurpose::Practice,
            TopicMode::Standard,
        );
        assert_eq!(check(quiz, 2, Some(Outcome::Incorrect)), Ok(()));
        assert_eq!(
            check(quiz, 2, Some(Outcome::Correct)),
            Err(AttemptRuleError::OutOfOrder)
        );
        assert_eq!(
            check(quiz, 3, Some(Outcome::Incorrect)),
            Err(AttemptRuleError::Limit)
        );
        let single = Attempt::max_attempts(
            ExerciseKind::QuizSingle,
            OpenAnswerPurpose::Practice,
            TopicMode::Standard,
        );
        assert_eq!(
            check(single, 2, Some(Outcome::Incorrect)),
            Err(AttemptRuleError::Limit)
        );
        let open = Attempt::max_attempts(
            ExerciseKind::OpenAnswer,
            OpenAnswerPurpose::Practice,
            TopicMode::Standard,
        );
        assert_eq!(
            check(open, 2, Some(Outcome::Incorrect)),
            Err(AttemptRuleError::Limit)
        );
    }

    #[test]
    fn reported_outcomes_respect_the_kind() {
        use Outcome::{Correct, Incorrect, Partial};
        assert_eq!(
            Outcome::parse_reported(ExerciseKind::QuizMulti, "partial"),
            Some(Partial)
        );
        assert_eq!(
            Outcome::parse_reported(ExerciseKind::QuizSingle, "partial"),
            None
        );
        assert_eq!(
            Outcome::parse_reported(ExerciseKind::OrderSteps, "partial"),
            None
        );
        assert_eq!(
            Outcome::parse_reported(ExerciseKind::FillBlank, "correct"),
            Some(Correct)
        );
        assert_eq!(
            Outcome::parse_reported(ExerciseKind::FillBlank, "incorrect"),
            Some(Incorrect)
        );
        assert_eq!(
            Outcome::parse_reported(ExerciseKind::FillBlank, "pending"),
            None
        );
    }

    #[test]
    fn answers_round_trip_through_json() {
        let cases = [
            (ExerciseKind::QuizSingle, Answer::Option("b".into())),
            (
                ExerciseKind::QuizMulti,
                Answer::Options(vec!["a".into(), "c".into()]),
            ),
            (
                ExerciseKind::FillBlank,
                Answer::Blanks([("b1".to_owned(), "borrow".to_owned())].into()),
            ),
            (
                ExerciseKind::OrderSteps,
                Answer::Steps(vec!["s2".into(), "s1".into()]),
            ),
            (ExerciseKind::Flashcard, Answer::Rating(Rating::Hard)),
            (ExerciseKind::OpenAnswer, Answer::Text("perché".into())),
        ];
        for (kind, answer) in cases {
            assert_eq!(Answer::from_json(kind, &answer.to_json()), Some(answer));
        }
    }
}
