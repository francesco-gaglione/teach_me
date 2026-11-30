//! Topic completion and assessment retry (socratic mode,
//! `docs/contracts/skills.md` §7.8 and §8).
//!
//! Pure functions: the use case reads the skills and the clock and persists the result.

use time::{Duration, OffsetDateTime};

use crate::skill::{Skill, SkillLevel, SkillStatus};
use crate::topic::TopicMode;

/// Wait after a failed assessment, counted from its end (§7.8).
pub const ASSESSMENT_COOLDOWN: Duration = Duration::hours(24);

/// Active skills that must drop below target to send a completed topic back to a recheck.
pub const RECHECK_THRESHOLD: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopicCompletion {
    InProgress,
    Completed,
    NeedsRecheck,
}

impl TopicCompletion {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InProgress => "in_progress",
            Self::Completed => "completed",
            Self::NeedsRecheck => "needs_recheck",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown topic completion `{0}`")]
pub struct UnknownTopicCompletion(pub String);

impl std::str::FromStr for TopicCompletion {
    type Err = UnknownTopicCompletion;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s {
            "in_progress" => Self::InProgress,
            "completed" => Self::Completed,
            "needs_recheck" => Self::NeedsRecheck,
            other => return Err(UnknownTopicCompletion(other.to_owned())),
        })
    }
}

fn active(skills: &[Skill]) -> impl Iterator<Item = &Skill> {
    skills.iter().filter(|s| s.status == SkillStatus::Active)
}

/// Whether every active skill is at `target`. A topic with no active skill is
/// not "at target": completion must never come from an empty decomposition.
#[must_use]
pub fn all_at_target(skills: &[Skill], target: SkillLevel) -> bool {
    let mut any = false;
    for s in active(skills) {
        any = true;
        if s.level < target {
            return false;
        }
    }
    any
}

/// Number of active skills below `target`.
#[must_use]
pub fn skills_below_target(skills: &[Skill], target: SkillLevel) -> usize {
    active(skills).filter(|s| s.level < target).count()
}

/// What triggered the completion check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompletionTrigger {
    /// A skill level changed (promotion or demotion).
    SkillsChanged,
    FinalAssessmentPassed,
}

/// Completion state after an event on the topic (§8). The mode is not
/// recomputed by itself when it changes: the rules apply at the next trigger.
///
/// - `in_progress` or `needs_recheck` become `completed` with every active
///   skill at target and: in socratic mode, a passed final assessment; in
///   standard mode, nothing more (the assessment is optional), though a passed
///   one also qualifies. A passed assessment with skills below target does not
///   complete in either mode (it cannot happen: the assessment unlocks at target).
/// - `completed` becomes `needs_recheck` when 2 or more active skills are
///   below target, in both modes.
/// - A topic with no active skills never completes.
#[must_use]
pub fn next_completion(
    current: TopicCompletion,
    mode: TopicMode,
    skills: &[Skill],
    target: SkillLevel,
    trigger: CompletionTrigger,
) -> TopicCompletion {
    match current {
        TopicCompletion::InProgress | TopicCompletion::NeedsRecheck => {
            let qualifies = match (mode, trigger) {
                (_, CompletionTrigger::FinalAssessmentPassed) | (TopicMode::Standard, _) => true,
                (TopicMode::Socratic, CompletionTrigger::SkillsChanged) => false,
            };
            if qualifies && all_at_target(skills, target) {
                TopicCompletion::Completed
            } else {
                current
            }
        }
        TopicCompletion::Completed => completion_after_target_change(current, skills, target),
    }
}

/// Completion state of a topic when the rule "`completed` -> `needs_recheck`"
/// is evaluated against `target` (§8): 2 or more active skills below it. It
/// is the only source of that rule: `next_completion` calls it too, and a PATCH
/// carrying `target_level` applies it even when the value is unchanged, so a
/// retried request converges. It never completes a topic (lowering the target
/// must not, though `next_completion` would in standard mode): any other
/// state is returned as is.
#[must_use]
pub fn completion_after_target_change(
    current: TopicCompletion,
    skills: &[Skill],
    target: SkillLevel,
) -> TopicCompletion {
    if current == TopicCompletion::Completed
        && skills_below_target(skills, target) >= RECHECK_THRESHOLD
    {
        TopicCompletion::NeedsRecheck
    } else {
        current
    }
}

/// Whether an assessment that failed can be taken again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssessmentRetry {
    Ready,
    /// Some active skill is below target: the lessons come first.
    SkillsBelowTarget,
    /// The cooldown has not elapsed; the assessment opens at `available_at`.
    CoolingDown {
        available_at: OffsetDateTime,
    },
}

/// Retry of a failed assessment: only with the skills back at `target` and at
/// least 24 hours after the end of the failed attempt (`failed_ended_at`).
/// With both conditions missing, the skills come first, as in the next-step
/// order (§9), so the wait is shown only once the skills are ready.
///
/// For a branch assessment the caller passes only the branch's active skills;
/// for the final assessment, all the topic's.
#[must_use]
pub fn assessment_retry(
    skills: &[Skill],
    target: SkillLevel,
    failed_ended_at: OffsetDateTime,
    now: OffsetDateTime,
) -> AssessmentRetry {
    if !all_at_target(skills, target) {
        return AssessmentRetry::SkillsBelowTarget;
    }
    let available_at = failed_ended_at + ASSESSMENT_COOLDOWN;
    if now < available_at {
        AssessmentRetry::CoolingDown { available_at }
    } else {
        AssessmentRetry::Ready
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skill::SkillKey;
    use time::macros::datetime;

    fn lvl(n: u8) -> SkillLevel {
        SkillLevel::new(n).expect("valid level")
    }

    fn skill(i: u32, level: u8, status: SkillStatus) -> Skill {
        Skill {
            key: SkillKey::parse(&format!("s{i}")).expect("key"),
            branch_key: SkillKey::parse("main").expect("key"),
            name: format!("s{i}"),
            description: String::new(),
            position: i,
            status,
            level: lvl(level),
            peak_level: lvl(level),
            estimated: false,
            last_checked_at: None,
            level_changed_at: None,
            recheck_due_at: None,
            last_demoted_at: None,
        }
    }

    fn skills(levels: &[u8]) -> Vec<Skill> {
        levels
            .iter()
            .enumerate()
            .map(|(i, l)| skill(u32::try_from(i).expect("small"), *l, SkillStatus::Active))
            .collect()
    }

    use CompletionTrigger::{FinalAssessmentPassed as Final, SkillsChanged as Skills};
    use TopicCompletion::{Completed, InProgress, NeedsRecheck};
    use TopicMode::{Socratic, Standard};

    fn next(
        cur: TopicCompletion,
        mode: TopicMode,
        s: &[Skill],
        target: u8,
        t: CompletionTrigger,
    ) -> TopicCompletion {
        next_completion(cur, mode, s, lvl(target), t)
    }

    #[test]
    fn socratic_completes_only_with_final_passed_and_all_at_target() {
        let s = skills(&[4, 4, 4, 4]);
        assert_eq!(next(InProgress, Socratic, &s, 4, Final), Completed);
        assert_eq!(next(InProgress, Socratic, &s, 4, Skills), InProgress);
        let low = skills(&[4, 3, 4, 4]);
        assert_eq!(next(InProgress, Socratic, &low, 4, Final), InProgress);
    }

    #[test]
    fn standard_completes_when_all_at_target_without_assessment() {
        let s = skills(&[4, 5, 4, 4]);
        assert_eq!(next(InProgress, Standard, &s, 4, Skills), Completed);
        assert_eq!(next(InProgress, Standard, &s, 4, Final), Completed);
        let low = skills(&[4, 3, 4, 4]);
        assert_eq!(next(InProgress, Standard, &low, 4, Skills), InProgress);
        assert_eq!(next(InProgress, Standard, &low, 4, Final), InProgress);
    }

    #[test]
    fn retired_skills_are_ignored() {
        let mut s = skills(&[4, 4, 4, 4]);
        s.push(skill(9, 0, SkillStatus::Retired));
        assert!(all_at_target(&s, lvl(4)));
        assert_eq!(next(InProgress, Socratic, &s, 4, Final), Completed);
        let mut s = skills(&[4, 3, 4, 4]);
        s.push(skill(9, 0, SkillStatus::Retired));
        assert_eq!(next(Completed, Standard, &s, 4, Skills), Completed);
    }

    #[test]
    fn no_active_skill_never_completes() {
        let s = vec![skill(0, 5, SkillStatus::Retired)];
        assert!(!all_at_target(&s, lvl(4)));
        for mode in [Standard, Socratic] {
            for t in [Skills, Final] {
                assert_eq!(next(InProgress, mode, &s, 4, t), InProgress);
                assert_eq!(next(NeedsRecheck, mode, &s, 4, t), NeedsRecheck);
            }
        }
    }

    #[test]
    fn completed_with_one_skill_below_target_stays_completed() {
        let s = skills(&[4, 3, 4, 4]);
        for mode in [Standard, Socratic] {
            assert_eq!(next(Completed, mode, &s, 4, Skills), Completed);
        }
    }

    #[test]
    fn completed_with_two_skills_below_target_needs_recheck_in_both_modes() {
        let s = skills(&[4, 3, 2, 4]);
        for mode in [Standard, Socratic] {
            assert_eq!(next(Completed, mode, &s, 4, Skills), NeedsRecheck);
        }
    }

    #[test]
    fn completed_stays_completed_on_a_passed_final() {
        let s = skills(&[4, 4, 4, 4]);
        for mode in [Standard, Socratic] {
            assert_eq!(next(Completed, mode, &s, 4, Final), Completed);
        }
    }

    #[test]
    fn socratic_needs_recheck_clears_only_with_a_new_final() {
        let s = skills(&[4, 4, 4, 4]);
        assert_eq!(next(NeedsRecheck, Socratic, &s, 4, Skills), NeedsRecheck);
        assert_eq!(next(NeedsRecheck, Socratic, &s, 4, Final), Completed);
        let low = skills(&[4, 4, 3, 4]);
        assert_eq!(next(NeedsRecheck, Socratic, &low, 4, Final), NeedsRecheck);
    }

    #[test]
    fn standard_needs_recheck_clears_when_skills_are_back_at_target() {
        let s = skills(&[4, 4, 4, 4]);
        assert_eq!(next(NeedsRecheck, Standard, &s, 4, Skills), Completed);
        assert_eq!(next(NeedsRecheck, Standard, &s, 4, Final), Completed);
        let low = skills(&[4, 4, 3, 4]);
        assert_eq!(next(NeedsRecheck, Standard, &low, 4, Skills), NeedsRecheck);
    }

    #[test]
    fn mode_change_does_not_recompute_by_itself() {
        // A socratic topic in progress with every skill at target: switching to
        // standard changes nothing until the next trigger evaluates the rules.
        let s = skills(&[4, 4, 4, 4]);
        assert_eq!(next(InProgress, Socratic, &s, 4, Skills), InProgress);
        assert_eq!(next(InProgress, Standard, &s, 4, Skills), Completed);
    }

    #[test]
    fn target_5_counts_level_4_as_below() {
        let s = skills(&[5, 4, 4, 5]);
        assert_eq!(next(Completed, Socratic, &s, 5, Skills), NeedsRecheck);
        assert_eq!(skills_below_target(&s, lvl(5)), 2);
    }

    fn after(cur: TopicCompletion, s: &[Skill], new: u8) -> TopicCompletion {
        completion_after_target_change(cur, s, lvl(new))
    }

    #[test]
    fn raising_the_target_with_two_below_needs_recheck() {
        let s = skills(&[5, 4, 4, 5]);
        assert_eq!(after(Completed, &s, 5), NeedsRecheck);
    }

    #[test]
    fn raising_the_target_with_one_below_stays_completed() {
        let s = skills(&[5, 4, 5, 5]);
        assert_eq!(after(Completed, &s, 5), Completed);
    }

    #[test]
    fn raising_the_target_ignores_retired_skills() {
        let mut s = skills(&[5, 4, 5, 5]);
        s.push(skill(9, 0, SkillStatus::Retired));
        assert_eq!(after(Completed, &s, 5), Completed);
    }

    #[test]
    fn lowering_the_target_never_completes() {
        let s = skills(&[4, 4, 4, 4]);
        assert_eq!(after(InProgress, &s, 4), InProgress);
        assert_eq!(after(NeedsRecheck, &s, 4), NeedsRecheck);
    }

    #[test]
    fn other_states_and_an_unchanged_target_are_left_alone() {
        let low = skills(&[3, 3, 3, 3]);
        assert_eq!(after(InProgress, &low, 5), InProgress);
        assert_eq!(after(NeedsRecheck, &low, 5), NeedsRecheck);
        assert_eq!(after(Completed, &skills(&[4, 4, 4, 4]), 4), Completed);
    }

    #[test]
    fn the_rule_is_applied_even_with_an_unchanged_or_lowered_target() {
        // A retried PATCH converges; a lowered target still measures against it.
        let low = skills(&[3, 3, 4, 4]);
        assert_eq!(after(Completed, &low, 4), NeedsRecheck);
        assert_eq!(after(Completed, &skills(&[4, 4, 3, 5]), 4), Completed);
    }

    fn t0() -> OffsetDateTime {
        datetime!(2026-01-01 08:00 UTC)
    }

    #[test]
    fn retry_waits_for_skills_first() {
        let s = skills(&[4, 3]);
        let now = t0() + Duration::hours(100);
        assert_eq!(
            assessment_retry(&s, lvl(4), t0(), now),
            AssessmentRetry::SkillsBelowTarget
        );
        // Skills missing and cooldown still running: skills still come first.
        assert_eq!(
            assessment_retry(&s, lvl(4), t0(), t0()),
            AssessmentRetry::SkillsBelowTarget
        );
    }

    #[test]
    fn retry_cooldown_boundary() {
        let s = skills(&[4, 4]);
        let open = t0() + ASSESSMENT_COOLDOWN;
        assert_eq!(
            assessment_retry(&s, lvl(4), t0(), open - Duration::seconds(1)),
            AssessmentRetry::CoolingDown { available_at: open }
        );
        assert_eq!(
            assessment_retry(&s, lvl(4), t0(), open),
            AssessmentRetry::Ready
        );
        assert_eq!(
            assessment_retry(&s, lvl(4), t0(), open + Duration::hours(5)),
            AssessmentRetry::Ready
        );
    }
}
