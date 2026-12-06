//! What a finished diagnostic or assessment lesson decides: the placement of a
//! skill (`docs/contracts/skills.md` §7.4) and the `assessment_result` (§7.8).
//!
//! Pure functions: the use case reads the attempts and the skills and stores
//! the outcome.

use time::OffsetDateTime;

use crate::learning::{
    AssessmentLesson, AssessmentResult, AssessmentStatus, Attempt, ExerciseKind, LessonExercises,
    LessonKind, Outcome,
};
use crate::lesson::OpenAnswerPurpose;
use crate::next_step::{AssessmentScope, FailedAssessment};
use crate::skill::{Skill, SkillKey, SkillLevel};
use crate::tutor_session::{
    AssessmentKind, Slot, SlotKind, SlotStatus, SlotVerdict, TutorSession, TutorSessionStatus,
};

fn level(n: u8) -> SkillLevel {
    // 0..=3 are always valid levels; the fallback is unreachable.
    SkillLevel::new(n).unwrap_or(SkillLevel::ZERO)
}

/// Placement of a skill from a diagnostic lesson (§7.4): one medium and, when
/// the skill has one, one hard question. `partial` counts as wrong, so the
/// caller passes only `correct` as right. A skill with the medium question
/// alone is placed 2 or 0.
#[must_use]
pub fn lesson_placement(medium_right: bool, hard_right: Option<bool>) -> SkillLevel {
    match (medium_right, hard_right) {
        (true, Some(true)) => level(3),
        (true, Some(false) | None) | (false, Some(true)) => level(2),
        (false, Some(false) | None) => SkillLevel::ZERO,
    }
}

/// The skill after a placement (§7.4). `first` is a skill never placed by an
/// earlier diagnostic lesson: the formula `max(level, min(placement, peak))`
/// would keep its 0, so the placement raises it (never lowers it); only an
/// `estimated` skill takes a lower placement.
///
/// `since` is the `created_at` of the earliest diagnostic evidence of the
/// skill in this lesson: the new `level_changed_at` when the placement
/// changes the level (a repeat that changes nothing keeps the progress
/// already made toward the next level).
#[must_use]
pub fn apply_placement(
    skill: &Skill,
    placement: SkillLevel,
    first: bool,
    since: OffsetDateTime,
) -> Skill {
    let mut placed = skill.clone();
    let overrides = skill.estimated || first;
    placed.level = if skill.estimated {
        // An estimate is confirmed or lowered, never kept.
        placement
    } else if first {
        // A level already held (a topic switched from standard mode) is not
        // taken away by a first diagnostic.
        skill.level.max(placement)
    } else {
        skill.level.max(placement.min(skill.peak_level))
    };
    if overrides {
        // A placement is a level gained: a repeat can restore up to it.
        placed.peak_level = skill.peak_level.max(placement);
    }
    placed.estimated = false;
    // A placement that leaves the level where it was is no change: it must not
    // restart the progress clock toward the next level.
    if placed.level != skill.level {
        placed.level_changed_at = Some(since);
    }
    placed
}

/// `assessment_result` of an assessment lesson (§7.8), from the first attempt
/// of each question: a wrong, partial or missing answer fails the assessment,
/// and so does an integrated problem that did not get every point of its
/// rubric (`Outcome::Correct`).
#[must_use]
pub fn assessment_outcome(exercises: &LessonExercises, attempts: &[Attempt]) -> AssessmentResult {
    let first = |block: &str| {
        attempts
            .iter()
            .find(|a| a.block_id == block && a.attempt_number == 1)
    };
    let mut failed: Vec<SkillKey> = Vec::new();
    let mut checked = 0_usize;
    let mut any_wrong = false;
    let mut integrated_passed = None;
    for e in exercises.iter() {
        let correct = first(&e.id).is_some_and(|a| a.outcome == Outcome::Correct);
        if e.purpose == OpenAnswerPurpose::Integrated {
            integrated_passed = Some(correct);
            continue;
        }
        if e.kind == ExerciseKind::Flashcard {
            continue;
        }
        checked += 1;
        if !correct {
            any_wrong = true;
            if let Some(skill) = &e.skill
                && !failed.contains(skill)
            {
                failed.push(skill.clone());
            }
        }
    }
    let passed = checked > 0 && !any_wrong && integrated_passed != Some(false);
    AssessmentResult {
        status: if passed {
            AssessmentStatus::Passed
        } else {
            AssessmentStatus::Failed
        },
        failed_skill_keys: failed,
        integrated_passed,
    }
}

/// The failed assessments with their end, for the cooldown (§7.8): a branch
/// assessment is scoped to its branch, the final one to the topic. Results
/// not computed yet, passed ones and diagnostics are no failure.
#[must_use]
pub fn failed_assessments(lessons: &[AssessmentLesson]) -> Vec<FailedAssessment> {
    lessons
        .iter()
        .filter(|l| {
            l.result
                .as_ref()
                .is_some_and(|r| r.status == AssessmentStatus::Failed)
        })
        .filter_map(|l| {
            let ended_at = l.ended_at?;
            let scope = match (l.kind, &l.branch_key) {
                (LessonKind::BranchAssessment, Some(b)) => AssessmentScope::Branch(b.clone()),
                (LessonKind::FinalAssessment, _) => AssessmentScope::Final,
                _ => return None,
            };
            Some(FailedAssessment { scope, ended_at })
        })
        .collect()
}

/// Whether a final assessment was ever passed: sticky (§3).
#[must_use]
pub fn final_assessment_passed(lessons: &[AssessmentLesson]) -> bool {
    lessons.iter().any(|l| {
        l.kind == LessonKind::FinalAssessment
            && l.result
                .as_ref()
                .is_some_and(|r| r.status == AssessmentStatus::Passed)
    })
}

/// What the slots of a chat assessment decide (`chat.md` §6.1, decision D of
/// #40): the same `AssessmentResult` a lesson stores, plus the slots still
/// waiting for the Grader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatAssessmentOutcome {
    /// `Failed` as soon as one slot is failed; `Pending` while a slot waits
    /// for the Grader or was voided (neither passes nor fails the learner);
    /// `Passed` only when every slot was graded `correct`.
    pub result: AssessmentResult,
    pub pending_count: u32,
}

/// The result of a chat assessment from its slots. Each slot counts once (a
/// chat slot has a single graded attempt). A slot is failed when it was graded
/// other than `correct`, or when it was left unanswered: `open` at the finish,
/// or voided by the finish (a void slot with no answer; one voided after an
/// answer is a Grader that never replied, not the learner's failure). An
/// `integrated` slot also fails with a rubric point missing, which the Grader
/// reports as a verdict other than `correct`.
#[must_use]
pub fn chat_assessment_outcome(slots: &[Slot]) -> ChatAssessmentOutcome {
    let mut failed: Vec<SkillKey> = Vec::new();
    let mut any_failed = false;
    let mut waiting = false;
    let mut pending = 0_u32;
    let mut integrated_passed = None;
    let mut checked = 0_usize;
    for slot in slots {
        let integrated = slot.plan.kind == SlotKind::Integrated;
        let right = match slot.status {
            SlotStatus::Graded => Some(slot.verdict == Some(SlotVerdict::Correct)),
            SlotStatus::Open => Some(false),
            SlotStatus::Void if slot.answer_message_id.is_none() => Some(false),
            SlotStatus::Void => {
                waiting = true;
                None
            }
            SlotStatus::Pending => {
                waiting = true;
                pending += 1;
                None
            }
        };
        let Some(right) = right else { continue };
        checked += 1;
        if integrated {
            integrated_passed = Some(right);
        }
        if !right {
            any_failed = true;
            if let Some(skill) = &slot.plan.skill_key
                && !failed.contains(skill)
            {
                failed.push(skill.clone());
            }
        }
    }
    let status = if any_failed {
        AssessmentStatus::Failed
    } else if waiting || checked == 0 {
        AssessmentStatus::Pending
    } else {
        AssessmentStatus::Passed
    };
    ChatAssessmentOutcome {
        result: AssessmentResult {
            status,
            failed_skill_keys: failed,
            integrated_passed,
        },
        pending_count: pending,
    }
}

/// `SessionResult::passed` of an outcome: `None` while it is not decided.
#[must_use]
pub const fn outcome_passed(status: AssessmentStatus) -> Option<bool> {
    match status {
        AssessmentStatus::Passed => Some(true),
        AssessmentStatus::Failed => Some(false),
        AssessmentStatus::Pending => None,
    }
}

/// The finished chat assessments with their end, for the cooldown (§7.8): the
/// ones whose result says `passed = false`, from their `finished_at`.
#[must_use]
pub fn failed_chat_assessments(sessions: &[TutorSession]) -> Vec<FailedAssessment> {
    sessions
        .iter()
        .filter(|s| s.status == TutorSessionStatus::Finished)
        .filter(|s| s.result.as_ref().is_some_and(|r| r.passed == Some(false)))
        .filter_map(|s| {
            let ended_at = s.finished_at?;
            let scope = match (s.assessment_kind?, &s.branch_key) {
                (AssessmentKind::Branch, Some(b)) => AssessmentScope::Branch(b.clone()),
                (AssessmentKind::Final, _) => AssessmentScope::Final,
                _ => return None,
            };
            Some(FailedAssessment { scope, ended_at })
        })
        .collect()
}

/// Whether a final assessment in chat was ever passed: sticky (§3).
#[must_use]
pub fn final_chat_assessment_passed(sessions: &[TutorSession]) -> bool {
    sessions.iter().any(|s| {
        s.status == TutorSessionStatus::Finished
            && s.assessment_kind == Some(AssessmentKind::Final)
            && s.result.as_ref().is_some_and(|r| r.passed == Some(true))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(level: u8, estimated: bool) -> Skill {
        let key = |k: &str| SkillKey::parse(k).unwrap();
        Skill {
            key: key("a"),
            branch_key: key("main"),
            name: "A".into(),
            description: "d".into(),
            position: 0,
            status: crate::SkillStatus::Active,
            level: SkillLevel::new(level).unwrap(),
            peak_level: SkillLevel::new(level).unwrap(),
            estimated,
            last_checked_at: None,
            level_changed_at: None,
            recheck_due_at: None,
            last_demoted_at: None,
        }
    }

    #[test]
    fn a_placement_that_keeps_the_level_does_not_reset_level_changed_at() {
        let since = time::macros::datetime!(2026-12-01 10:00 UTC);
        let earlier = time::macros::datetime!(2026-11-01 10:00 UTC);
        let mut held = skill(2, false);
        held.level_changed_at = Some(earlier);
        let placed = apply_placement(&held, SkillLevel::new(2).unwrap(), true, since);
        assert_eq!(placed.level.get(), 2);
        assert_eq!(placed.level_changed_at, Some(earlier));
        // An estimate confirmed at the same level is no change either.
        let mut estimated = skill(2, true);
        estimated.level_changed_at = Some(earlier);
        let placed = apply_placement(&estimated, SkillLevel::new(2).unwrap(), true, since);
        assert!(!placed.estimated);
        assert_eq!(placed.level_changed_at, Some(earlier));
        // A level that moves still stamps it.
        let placed = apply_placement(&held, SkillLevel::new(3).unwrap(), true, since);
        assert_eq!(placed.level_changed_at, Some(since));
    }

    #[test]
    fn placement_follows_the_two_questions() {
        assert_eq!(lesson_placement(true, Some(true)).get(), 3);
        assert_eq!(lesson_placement(true, Some(false)).get(), 2);
        assert_eq!(lesson_placement(false, Some(true)).get(), 2);
        assert_eq!(lesson_placement(false, Some(false)).get(), 0);
        assert_eq!(lesson_placement(true, None).get(), 2);
        assert_eq!(lesson_placement(false, None).get(), 0);
    }

    fn chat_slot(i: u128, status: SlotStatus, answered: bool, right: bool) -> Slot {
        use crate::evidence::Probe;
        use crate::ids::{MessageId, SlotId, TutorSessionId};
        use crate::tutor_session::SlotPlan;
        use uuid::Uuid;
        let mut s = Slot::new(
            SlotId::new(Uuid::from_u128(i)),
            TutorSessionId::new(Uuid::from_u128(1)),
            u32::try_from(i).unwrap(),
            SlotPlan {
                kind: SlotKind::FinalSkill,
                skill_key: Some(SkillKey::parse(&format!("s{i}")).unwrap()),
                difficulty: None,
                probe: Probe::Standard,
                prepared_text: None,
                rubric: Some("r".into()),
                rubric_points: Vec::new(),
            },
            time::macros::datetime!(2026-12-05 10:00 UTC),
        )
        .unwrap();
        s.status = status;
        if answered {
            s.answer_message_id = Some(MessageId::new(Uuid::from_u128(100 + i)));
        }
        if status == SlotStatus::Graded {
            s.verdict = Some(if right {
                SlotVerdict::Correct
            } else {
                SlotVerdict::Incorrect
            });
        }
        s
    }

    #[test]
    fn a_slot_voided_after_an_answer_is_neither_passed_nor_failed() {
        // chat.md §6.5: an assessment with a `void` slot is not passed (and,
        // with `passed = None`, starts no cooldown).
        let slots = [
            chat_slot(0, SlotStatus::Graded, true, true),
            chat_slot(1, SlotStatus::Void, true, false),
        ];
        let out = chat_assessment_outcome(&slots);
        assert_eq!(out.result.status, AssessmentStatus::Pending);
        assert_eq!(outcome_passed(out.result.status), None);
        assert_eq!(out.pending_count, 0);
        // A void slot with no answer is the learner's failure.
        let slots = [
            chat_slot(0, SlotStatus::Graded, true, true),
            chat_slot(1, SlotStatus::Void, false, false),
        ];
        let out = chat_assessment_outcome(&slots);
        assert_eq!(out.result.status, AssessmentStatus::Failed);
    }
}
