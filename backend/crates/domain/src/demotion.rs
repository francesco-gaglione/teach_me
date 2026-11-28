//! Level demotion (socratic mode, `docs/contracts/skills.md` §7.3).
//!
//! Pure function over one skill: the use case persists the outcome.

use time::{Duration, OffsetDateTime};

use crate::evidence::{Evidence, EvidenceResult};
use crate::skill::SkillLevel;

/// Window of the "at most one demotion per day" rule: 24 hours rolling, no time zone.
pub const DEMOTION_WINDOW: Duration = Duration::hours(24);

/// Outcome of [`demote`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Demotion {
    pub level: SkillLevel,
    /// New value of the internal `last_demoted_at`: the evidence time when the
    /// level dropped, the previous value otherwise.
    pub last_demoted_at: Option<OffsetDateTime>,
    /// Whether the level dropped. The caller then sets `level_changed_at` to
    /// `last_demoted_at`.
    pub demoted: bool,
}

/// Applies one evidence to a skill at `level`.
///
/// A `fail` lowers the level by 1 when it is above 0 and the last demotion is
/// missing or older than 24 hours (strictly), measured from the evidence's
/// `created_at`. Any source counts (review `again`, surprise check, branch or
/// final assessment). Evidence that is not a `fail` changes nothing, and so does
/// running out of re-prompts: that creates no `fail` evidence. A fail swallowed
/// by the window or by level 0 does not move `last_demoted_at`.
#[must_use]
pub fn demote(
    level: SkillLevel,
    last_demoted_at: Option<OffsetDateTime>,
    evidence: &Evidence,
) -> Demotion {
    let unchanged = Demotion {
        level,
        last_demoted_at,
        demoted: false,
    };
    if evidence.result != EvidenceResult::Fail || level == SkillLevel::ZERO {
        return unchanged;
    }
    let window_open =
        last_demoted_at.is_none_or(|last| evidence.created_at - last > DEMOTION_WINDOW);
    if !window_open {
        return unchanged;
    }
    Demotion {
        // Invariant: level is above 0 here (checked above), so level - 1 is in 0..=5.
        level: SkillLevel::new(level.get() - 1).expect("level above 0 minus 1 is a valid level"),
        last_demoted_at: Some(evidence.created_at),
        demoted: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evidence::{
        EvidenceSource as S, EvidenceVerdict as V, ExerciseClass, Probe, Recall,
    };
    use time::macros::datetime;

    fn t0() -> OffsetDateTime {
        datetime!(2026-01-01 08:00 UTC)
    }

    fn lvl(n: u8) -> SkillLevel {
        SkillLevel::new(n).expect("valid level")
    }

    fn ev(source: S, verdict: V, at: OffsetDateTime) -> Evidence {
        Evidence::new(
            source,
            verdict,
            Recall::Unprompted,
            ExerciseClass::Open,
            Probe::Standard,
            None,
            at,
        )
        .expect("valid evidence")
    }

    fn fail_at(at: OffsetDateTime) -> Evidence {
        ev(S::SurpriseCheck, V::Incorrect, at)
    }

    #[test]
    fn every_failing_source_lowers_by_one() {
        for e in [
            ev(S::Review, V::Again, t0()),
            ev(S::SurpriseCheck, V::Incorrect, t0()),
            ev(S::SurpriseCheck, V::Partial, t0()),
            ev(S::BranchAssessment, V::Incorrect, t0()),
            ev(S::FinalAssessment, V::Partial, t0()),
        ] {
            let d = demote(lvl(3), None, &e);
            assert_eq!(d.level, lvl(2));
            assert_eq!(d.last_demoted_at, Some(t0()));
            assert!(d.demoted);
        }
    }

    #[test]
    fn pass_and_neutral_do_not_demote() {
        for e in [
            ev(S::SurpriseCheck, V::Correct, t0()),
            ev(S::Exercise, V::Incorrect, t0()),
            ev(S::FollowUp, V::Partial, t0()),
            ev(S::Diagnostic, V::Incorrect, t0()),
        ] {
            let d = demote(lvl(3), None, &e);
            assert_eq!(d.level, lvl(3));
            assert_eq!(d.last_demoted_at, None);
            assert!(!d.demoted);
        }
    }

    #[test]
    fn level_zero_is_the_floor_and_records_nothing() {
        let d = demote(lvl(0), None, &fail_at(t0()));
        assert_eq!(d.level, lvl(0));
        assert_eq!(d.last_demoted_at, None);
        assert!(!d.demoted);
    }

    #[test]
    fn level_one_drops_to_zero() {
        assert_eq!(demote(lvl(1), None, &fail_at(t0())).level, lvl(0));
    }

    #[test]
    fn second_fail_within_24_hours_is_ignored() {
        let first = demote(lvl(3), None, &fail_at(t0()));
        let at = t0() + Duration::hours(23) + Duration::minutes(59);
        let second = demote(first.level, first.last_demoted_at, &fail_at(at));
        assert_eq!(second.level, lvl(2));
        assert_eq!(second.last_demoted_at, Some(t0()));
        assert!(!second.demoted);
    }

    #[test]
    fn window_is_rolling_not_calendar_day() {
        // 23:00 then 01:00 the next calendar day: only 2 hours apart.
        let late = datetime!(2026-01-01 23:00 UTC);
        let early = datetime!(2026-01-02 01:00 UTC);
        let second = demote(lvl(2), Some(late), &fail_at(early));
        assert!(!second.demoted);
        // 24 h and 1 min after the last demotion the window is open again.
        let again = demote(
            lvl(2),
            Some(t0()),
            &fail_at(t0() + Duration::hours(24) + Duration::minutes(1)),
        );
        assert!(again.demoted);
    }

    #[test]
    fn exactly_24_hours_does_not_reopen_the_window() {
        // "Older than 24 hours" is read strictly.
        let at = t0() + Duration::hours(24);
        assert!(!demote(lvl(2), Some(t0()), &fail_at(at)).demoted);
        assert!(demote(lvl(2), Some(t0()), &fail_at(at + Duration::seconds(1))).demoted);
    }

    #[test]
    fn evidence_dated_before_the_last_demotion_is_ignored() {
        let last = t0() + Duration::hours(48);
        for ago in [Duration::hours(1), Duration::hours(30), Duration::days(10)] {
            let d = demote(lvl(3), Some(last), &fail_at(last - ago));
            assert!(!d.demoted);
            assert_eq!(d.level, lvl(3));
            assert_eq!(d.last_demoted_at, Some(last));
        }
    }

    #[test]
    fn level_above_target_still_drops_by_one() {
        // The demotion does not know the target: a kept level 5 under target 4 goes to 4.
        assert_eq!(demote(lvl(5), None, &fail_at(t0())).level, lvl(4));
    }

    #[test]
    fn a_swallowed_fail_does_not_extend_the_window() {
        let first = demote(lvl(4), None, &fail_at(t0()));
        let mid = demote(
            first.level,
            first.last_demoted_at,
            &fail_at(t0() + Duration::hours(20)),
        );
        assert_eq!(mid.last_demoted_at, Some(t0()));
        let later = demote(
            mid.level,
            mid.last_demoted_at,
            &fail_at(t0() + Duration::hours(25)),
        );
        assert_eq!(later.level, lvl(2));
    }
}
