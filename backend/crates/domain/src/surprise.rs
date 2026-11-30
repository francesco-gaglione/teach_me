//! Surprise checks in socratic mode (`docs/contracts/skills.md` §7.6-§7.7).
//!
//! When a lesson explains a skill (§7.6) a recheck is scheduled.
//! Otherwise surprise checks follow the priority order of §7.7.
//! The gap between consecutive surprise checks on the same skill is 48 hours.

use time::OffsetDateTime;

use crate::evidence::{Evidence, EvidenceResult, EvidenceSource, ExerciseClass, Probe, Recall};
use crate::skill::{Skill, SkillLevel, SkillStatus};

/// Gap between two consecutive surprise checks on the same skill.
pub const SURPRISE_GAP: time::Duration = time::Duration::hours(48);

/// Return the skill to surprise-check next.
///
/// Only `Active` skills are considered. Priority:
///
/// 1. Skills whose recheck is reached (`recheck_due_at <= now`), the earliest
///    due date wins (§7.6). A skill whose recheck is set but not reached was
///    just explained: it is no candidate at all, not even in the order below.
/// 2. Otherwise, the other active skills with `level >= 2` whose `last_checked_at` is
///    `None` or older than 48 hours, ordered by highest level first, then
///    oldest `last_checked_at` (None counts as oldest), then lowest position,
///    then key (§7.7).
#[must_use]
pub fn surprise_candidate(skills: &[Skill], now: OffsetDateTime) -> Option<&Skill> {
    let active = || skills.iter().filter(|s| s.status == SkillStatus::Active);
    if let Some(recheck) = active()
        .filter(|s| s.recheck_due_at.is_some_and(|due| due <= now))
        .min_by_key(|s| (s.recheck_due_at, s.position, s.key.clone()))
    {
        return Some(recheck);
    }
    active()
        .filter(|s| {
            s.recheck_due_at.is_none()
                && s.level.get() >= 2
                && s.last_checked_at
                    .is_none_or(|last| now - last > SURPRISE_GAP)
        })
        // Highest level, then oldest check (never checked first), then position, then key.
        .min_by(|a, b| {
            b.level
                .get()
                .cmp(&a.level.get())
                .then_with(|| a.last_checked_at.cmp(&b.last_checked_at))
                .then_with(|| a.position.cmp(&b.position))
                .then_with(|| a.key.cmp(&b.key))
        })
}

/// Whether a surprise check is due from chat given the last one.
///
/// Returns `true` when `last_chat_surprise_at` is `None` or the gap since it
/// exceeds 48 hours strictly.
#[must_use]
pub fn chat_surprise_due(
    last_chat_surprise_at: Option<OffsetDateTime>,
    now: OffsetDateTime,
) -> bool {
    match last_chat_surprise_at {
        None => true,
        Some(last) => (now - last) > SURPRISE_GAP,
    }
}

/// The probe a surprise check on `skill` must use (§7.7).
///
/// A skill at level 4 whose topic aims at 5 needs an `edge_case` and a
/// `teach_back` proof to climb (§7.2), so the check asks for the one still
/// missing among the evidence that counts toward level 5 now: passed, open,
/// unprompted, not a review, created after `level_changed_at`. With neither
/// proof, or with both (they exist but have not paired yet, so another one of
/// either kind cannot hurt), it asks for the `edge_case`. Any other skill gets
/// the standard probe.
#[must_use]
pub fn surprise_probe(skill: &Skill, target: SkillLevel, history: &[Evidence]) -> Probe {
    if skill.level.get() != 4 || target.get() < 5 {
        return Probe::Standard;
    }
    let has = |probe: Probe| {
        history.iter().any(|e| {
            e.probe == probe
                && e.result == EvidenceResult::Pass
                && e.source != EvidenceSource::Review
                && e.exercise_class == ExerciseClass::Open
                && e.recall == Recall::Unprompted
                && skill
                    .level_changed_at
                    .is_none_or(|since| e.created_at > since)
        })
    };
    match (has(Probe::EdgeCase), has(Probe::TeachBack)) {
        (true, false) => Probe::TeachBack,
        _ => Probe::EdgeCase,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evidence::{EvidenceVerdict, SessionKind, SessionRef};
    use crate::skill::SkillKey;
    use uuid::Uuid;

    fn make_skill(
        key: &str,
        level: u8,
        position: u32,
        status: SkillStatus,
        last_checked_at: Option<OffsetDateTime>,
        recheck_due_at: Option<OffsetDateTime>,
    ) -> Skill {
        Skill {
            key: SkillKey::parse(key).unwrap(),
            branch_key: SkillKey::parse("main").unwrap(),
            name: format!("Skill {key}"),
            description: "desc".into(),
            position,
            status,
            level: SkillLevel::new(level).unwrap(),
            peak_level: SkillLevel::new(level).unwrap(),
            estimated: false,
            last_checked_at,
            level_changed_at: None,
            recheck_due_at,
            last_demoted_at: None,
        }
    }

    fn base_time() -> OffsetDateTime {
        OffsetDateTime::UNIX_EPOCH
    }

    #[test]
    fn retired_skills_ignored() {
        let now = base_time();
        let s0 = make_skill("a", 3, 0, SkillStatus::Active, None, None);
        let s1 = make_skill("b", 3, 1, SkillStatus::Retired, None, None);
        assert_eq!(
            surprise_candidate(&[s0, s1], now).unwrap().key.as_str(),
            "a"
        );
    }

    #[test]
    fn recheck_wins_over_a_higher_level() {
        let now = base_time();
        let recheck = make_skill(
            "r",
            2,
            0,
            SkillStatus::Active,
            None,
            Some(now - time::Duration::hours(1)),
        );
        let high = make_skill(
            "h",
            5,
            0,
            SkillStatus::Active,
            Some(now - time::Duration::hours(72)),
            None,
        );
        assert_eq!(
            surprise_candidate(&[recheck, high], now)
                .unwrap()
                .key
                .as_str(),
            "r"
        );
    }

    #[test]
    fn earliest_recheck_wins() {
        let now = base_time();
        let early = make_skill(
            "e",
            2,
            0,
            SkillStatus::Active,
            None,
            Some(now - time::Duration::hours(2)),
        );
        let late = make_skill(
            "l",
            2,
            1,
            SkillStatus::Active,
            None,
            Some(now - time::Duration::hours(1)),
        );
        assert_eq!(
            surprise_candidate(&[late, early], now)
                .unwrap()
                .key
                .as_str(),
            "e"
        );
    }

    #[test]
    fn a_recheck_not_yet_reached_excludes_the_skill_entirely() {
        let now = base_time();
        let waiting = make_skill(
            "w",
            5,
            0,
            SkillStatus::Active,
            None,
            Some(now + time::Duration::hours(1)),
        );
        assert!(surprise_candidate(std::slice::from_ref(&waiting), now).is_none());
        let other = make_skill("o", 2, 1, SkillStatus::Active, None, None);
        assert_eq!(
            surprise_candidate(&[waiting, other], now)
                .unwrap()
                .key
                .as_str(),
            "o"
        );
    }

    #[test]
    fn a_recheck_due_exactly_now_is_reached() {
        let now = base_time();
        let s = make_skill("d", 1, 0, SkillStatus::Active, None, Some(now));
        assert_eq!(surprise_candidate(&[s], now).unwrap().key.as_str(), "d");
    }

    #[test]
    fn level_1_never_chosen() {
        let now = base_time();
        let s = make_skill("l1", 1, 0, SkillStatus::Active, None, None);
        assert!(surprise_candidate(&[s], now).is_none());
    }

    #[test]
    fn checked_47h_ago_excluded() {
        let now = base_time();
        let s = make_skill(
            "c",
            3,
            0,
            SkillStatus::Active,
            Some(now - time::Duration::hours(47)),
            None,
        );
        assert!(surprise_candidate(&[s], now).is_none());
    }

    #[test]
    fn checked_49h_ago_included() {
        let now = base_time();
        let s = make_skill(
            "c",
            3,
            0,
            SkillStatus::Active,
            Some(now - time::Duration::hours(49)),
            None,
        );
        assert_eq!(surprise_candidate(&[s], now).unwrap().key.as_str(), "c");
    }

    #[test]
    fn exactly_48h_excluded() {
        let now = base_time();
        let s = make_skill(
            "c",
            3,
            0,
            SkillStatus::Active,
            Some(now - time::Duration::hours(48)),
            None,
        );
        assert!(surprise_candidate(&[s], now).is_none());
    }

    #[test]
    fn highest_level_wins() {
        let now = base_time();
        let low = make_skill(
            "l",
            2,
            0,
            SkillStatus::Active,
            Some(now - time::Duration::hours(72)),
            None,
        );
        let high = make_skill(
            "h",
            4,
            0,
            SkillStatus::Active,
            Some(now - time::Duration::hours(72)),
            None,
        );
        assert_eq!(
            surprise_candidate(&[low, high], now).unwrap().key.as_str(),
            "h"
        );
    }

    #[test]
    fn tie_broken_by_oldest_last_checked_at_then_position() {
        let now = base_time();
        let older = make_skill(
            "a",
            3,
            1,
            SkillStatus::Active,
            Some(now - time::Duration::hours(72)),
            None,
        );
        let newer = make_skill(
            "b",
            3,
            0,
            SkillStatus::Active,
            Some(now - time::Duration::hours(49)),
            None,
        );
        // Same level, older last_checked_at wins
        assert_eq!(
            surprise_candidate(&[newer, older], now)
                .unwrap()
                .key
                .as_str(),
            "a"
        );
    }

    #[test]
    fn empty_returns_none() {
        assert!(surprise_candidate(&[], base_time()).is_none());
    }

    // Chat surprise due tests

    #[test]
    fn chat_none_is_true() {
        assert!(chat_surprise_due(None, base_time()));
    }

    #[test]
    fn chat_47h_is_false() {
        let now = base_time();
        assert!(!chat_surprise_due(
            Some(now - time::Duration::hours(47)),
            now
        ));
    }

    #[test]
    fn chat_48h_is_false() {
        let now = base_time();
        assert!(!chat_surprise_due(
            Some(now - time::Duration::hours(48)),
            now
        ));
    }

    #[test]
    fn chat_49h_is_true() {
        let now = base_time();
        assert!(chat_surprise_due(
            Some(now - time::Duration::hours(49)),
            now
        ));
    }

    // Probe tests

    fn proof(probe: Probe, result_ok: bool, at: OffsetDateTime) -> Evidence {
        Evidence::new(
            EvidenceSource::Exercise,
            if result_ok {
                EvidenceVerdict::Correct
            } else {
                EvidenceVerdict::Partial
            },
            Recall::Unprompted,
            ExerciseClass::Open,
            probe,
            Some(SessionRef {
                kind: SessionKind::Lesson,
                id: Uuid::nil(),
            }),
            at,
        )
        .unwrap()
    }

    fn lvl(n: u8) -> SkillLevel {
        SkillLevel::new(n).unwrap()
    }

    #[test]
    fn probe_is_standard_below_level_4_or_without_target_5() {
        let low = make_skill("a", 3, 0, SkillStatus::Active, None, None);
        let four = make_skill("a", 4, 0, SkillStatus::Active, None, None);
        assert_eq!(surprise_probe(&low, lvl(5), &[]), Probe::Standard);
        assert_eq!(surprise_probe(&four, lvl(4), &[]), Probe::Standard);
    }

    #[test]
    fn probe_asks_for_the_missing_proof_at_level_4() {
        let four = make_skill("a", 4, 0, SkillStatus::Active, None, None);
        let at = base_time();
        assert_eq!(surprise_probe(&four, lvl(5), &[]), Probe::EdgeCase);
        assert_eq!(
            surprise_probe(&four, lvl(5), &[proof(Probe::EdgeCase, true, at)]),
            Probe::TeachBack
        );
        assert_eq!(
            surprise_probe(&four, lvl(5), &[proof(Probe::TeachBack, true, at)]),
            Probe::EdgeCase
        );
        // Both present but unpaired: the edge case again.
        assert_eq!(
            surprise_probe(
                &four,
                lvl(5),
                &[
                    proof(Probe::EdgeCase, true, at),
                    proof(Probe::TeachBack, true, at)
                ]
            ),
            Probe::EdgeCase
        );
    }

    #[test]
    fn probe_ignores_failed_and_older_proofs() {
        let at = base_time();
        let mut four = make_skill("a", 4, 0, SkillStatus::Active, None, None);
        four.level_changed_at = Some(at);
        // A failed proof counts for nothing; one from before the level change is spent.
        let history = [
            proof(Probe::EdgeCase, false, at + time::Duration::hours(1)),
            proof(Probe::EdgeCase, true, at),
        ];
        assert_eq!(surprise_probe(&four, lvl(5), &history), Probe::EdgeCase);
        let after = [proof(Probe::EdgeCase, true, at + time::Duration::hours(1))];
        assert_eq!(surprise_probe(&four, lvl(5), &after), Probe::TeachBack);
    }
}
