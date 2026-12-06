//! Placement of a diagnostic held in chat (`docs/contracts/skills.md` §7.4):
//! which question comes next, and the level a skill is placed at.
//!
//! Pure rules over the slots of a session, so the chat form and the lesson
//! form (issue #15) read one definition. The chat form is adaptive: one
//! question per skill at medium difficulty, then a hard one if it was right
//! and an easy one if not.

use crate::evidence::Probe;
use crate::lesson::diagnostic_single_question_from;
use crate::skill::{Skill, SkillKey, SkillLevel, SkillStatus};
use crate::tutor_session::{Difficulty, Slot, SlotKind, SlotStatus, SlotVerdict};

/// What a skill still needs from the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Ask(Difficulty),
    /// A question of the skill is open or pending: nothing to ask yet.
    Waiting,
    Done,
}

/// The slots of one skill: its medium question and its follow-up (hard or easy).
fn of_skill<'a>(slots: &'a [Slot], key: &SkillKey) -> (Option<&'a Slot>, Option<&'a Slot>) {
    let mut mine = slots
        .iter()
        .filter(|s| s.plan.kind == SlotKind::Diagnostic && s.plan.skill_key.as_ref() == Some(key));
    let medium = mine
        .clone()
        .find(|s| s.plan.difficulty == Some(Difficulty::Medium));
    let follow_up = mine.find(|s| s.plan.difficulty != Some(Difficulty::Medium));
    (medium, follow_up)
}

/// Partial counts as wrong for placement (§7.4).
fn right(slot: &Slot) -> bool {
    slot.verdict == Some(SlotVerdict::Correct)
}

fn step(slots: &[Slot], key: &SkillKey, single: bool) -> Step {
    let (medium, follow_up) = of_skill(slots, key);
    let Some(medium) = medium else {
        return Step::Ask(Difficulty::Medium);
    };
    match medium.status {
        // A pending medium question is skipped: the plan moves to another
        // skill and comes back once it is graded (chat.md §6.5).
        SlotStatus::Open | SlotStatus::Pending => Step::Waiting,
        SlotStatus::Void => Step::Done,
        SlotStatus::Graded if single => Step::Done,
        SlotStatus::Graded => match follow_up {
            None if right(medium) => Step::Ask(Difficulty::Hard),
            None => Step::Ask(Difficulty::Easy),
            Some(f) if matches!(f.status, SlotStatus::Open | SlotStatus::Pending) => Step::Waiting,
            Some(_) => Step::Done,
        },
    }
}

/// The active skills of a branch in plan order, each with whether it gets the
/// medium question only: with more than 6 skills the last `2n - 12` do, as in
/// the lesson form.
///
/// The plan is recomputed from the active skills at every call, never stored.
/// When a skill is retired mid-session the count and the positions shift: the
/// medium-only tail may start on another skill, and the questions already asked
/// stay as they are (a skill that already has its follow-up counts as done).
/// The session may then ask a little more or less than the 12 of §7.4, which
/// is harmless: a skill is only ever placed from the slots it has.
fn plan_order(skills: &[Skill]) -> Vec<(&Skill, bool)> {
    let mut active: Vec<&Skill> = skills
        .iter()
        .filter(|s| s.status == SkillStatus::Active)
        .collect();
    active.sort_by_key(|s| s.position);
    let single_from = diagnostic_single_question_from(active.len());
    active
        .into_iter()
        .enumerate()
        .map(|(i, s)| (s, i >= single_from))
        .collect()
}

/// The next question: the first skill, by position, that needs one. `None`
/// when the plan is exhausted.
///
/// The 12 questions per branch of §7.4 are a rule of the lesson form. Here it
/// holds up to 12 skills (the plan is the same); from 12 skills up every
/// skill gets its one question, as the lesson rule saturates, so a branch of
/// `n > 12` skills gets `n` questions rather than leaving skills unplaced.
#[must_use]
pub fn next_question(skills: &[Skill], slots: &[Slot]) -> Option<(SkillKey, Difficulty)> {
    plan_order(skills).into_iter().find_map(|(skill, single)| {
        match step(slots, &skill.key, single) {
            Step::Ask(difficulty) => Some((skill.key.clone(), difficulty)),
            Step::Waiting | Step::Done => None,
        }
    })
}

/// An upper bound on the questions still to ask once the ones in `slots` are
/// answered (the follow-up of a skill depends on its medium answer, so the
/// count does not depend on it).
#[must_use]
pub fn questions_left(skills: &[Skill], slots: &[Slot]) -> usize {
    plan_order(skills)
        .into_iter()
        .map(|(skill, single)| {
            let (medium, follow_up) = of_skill(slots, &skill.key);
            match medium {
                None => 1 + usize::from(!single),
                Some(m) if m.status == SlotStatus::Void => 0,
                Some(_) => usize::from(!single && follow_up.is_none()),
            }
        })
        .sum()
}

/// Where a skill ended up when no more questions are asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// The level the answers place the skill at (0-3).
    Placed(u8),
    /// A question is still waiting for its grade (`pending`).
    UnderEvaluation,
    /// Not asked, or its medium question was voided: no evidence to place on.
    Unplaced,
}

/// The placement of one skill once the session asks nothing more (§7.4,
/// §6.5): medium right then hard right 3, wrong 2; medium wrong then easy
/// right 1, wrong 0; a skill with the medium question alone (the last ones of
/// a long branch, or one whose follow-up never came) is 2 right, 0 wrong.
#[must_use]
pub fn placement(skills: &[Skill], slots: &[Slot], key: &SkillKey) -> Placement {
    let single = plan_order(skills)
        .into_iter()
        .find(|(s, _)| s.key == *key)
        .is_some_and(|(_, single)| single);
    let (medium, follow_up) = of_skill(slots, key);
    let Some(medium) = medium else {
        return Placement::Unplaced;
    };
    match medium.status {
        SlotStatus::Void => return Placement::Unplaced,
        SlotStatus::Open | SlotStatus::Pending => return Placement::UnderEvaluation,
        SlotStatus::Graded => {}
    }
    let medium_right = right(medium);
    let alone = Placement::Placed(if medium_right { 2 } else { 0 });
    if single {
        return alone;
    }
    match follow_up {
        None => alone,
        Some(f) => match f.status {
            SlotStatus::Void => alone,
            SlotStatus::Open | SlotStatus::Pending => Placement::UnderEvaluation,
            SlotStatus::Graded => Placement::Placed(match (medium_right, right(f)) {
                (true, true) => 3,
                (true, false) => 2,
                (false, true) => 1,
                (false, false) => 0,
            }),
        },
    }
}

/// The probe of every diagnostic question: the diagnosis measures the level,
/// not the proofs of level 5.
pub const DIAGNOSTIC_PROBE: Probe = Probe::Standard;

/// Level and peak of a skill after the placement `placed` (§7.4).
///
/// - A skill whose level is only an estimate takes the placement even when it
///   is lower: the diagnosis confirms or lowers it.
/// - The first diagnosis of the skill sets what was never gained:
///   `max(level, placement)`.
/// - A repeated diagnosis only restores what was lost:
///   `max(level, min(placement, peak_level))`, and never moves the peak.
///
/// The peak follows the placement whenever it is a first measure (an estimate
/// or a first diagnosis): it is the highest level ever gained.
#[must_use]
pub fn placed_levels(skill: &Skill, placed: u8, first_diagnosis: bool) -> (SkillLevel, SkillLevel) {
    // A placement is 0-3, always a valid level.
    let placed = SkillLevel::new(placed).unwrap_or(SkillLevel::ZERO);
    if skill.estimated {
        return (placed, skill.peak_level.max(placed));
    }
    if first_diagnosis {
        return (skill.level.max(placed), skill.peak_level.max(placed));
    }
    (
        skill.level.max(placed.min(skill.peak_level)),
        skill.peak_level,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{SlotId, TutorSessionId};
    use crate::tutor_session::SlotPlan;
    use time::macros::datetime;
    use uuid::Uuid;

    fn key(s: &str) -> SkillKey {
        SkillKey::parse(s).expect("key")
    }

    fn skill(k: &str, position: u32, level: u8) -> Skill {
        let level = SkillLevel::new(level).expect("level");
        Skill {
            key: key(k),
            branch_key: key("b"),
            name: k.into(),
            description: "d".into(),
            position,
            status: SkillStatus::Active,
            level,
            peak_level: level,
            estimated: false,
            last_checked_at: None,
            level_changed_at: None,
            recheck_due_at: None,
            last_demoted_at: None,
        }
    }

    fn skills(n: u32) -> Vec<Skill> {
        (0..n).map(|i| skill(&format!("s{i}"), i, 0)).collect()
    }

    /// A slot of `skill` at `difficulty` in `status` (`correct` for graded-right).
    fn slot(i: u128, skill: &str, difficulty: Difficulty, status: SlotStatus, right: bool) -> Slot {
        let mut s = Slot::new(
            SlotId::new(Uuid::from_u128(i)),
            TutorSessionId::new(Uuid::from_u128(1)),
            u32::try_from(i).expect("small"),
            SlotPlan {
                kind: SlotKind::Diagnostic,
                skill_key: Some(key(skill)),
                difficulty: Some(difficulty),
                probe: DIAGNOSTIC_PROBE,
                prepared_text: None,
                rubric: Some("r".into()),
                rubric_points: Vec::new(),
            },
            datetime!(2026-12-05 10:00:00 UTC),
        )
        .expect("slot");
        s.status = status;
        if status == SlotStatus::Graded {
            s.verdict = Some(if right {
                SlotVerdict::Correct
            } else {
                SlotVerdict::Partial
            });
        }
        s
    }

    use Difficulty::{Easy, Hard, Medium};
    use SlotStatus::{Graded, Open, Pending, Void};

    #[test]
    fn the_first_question_is_medium_on_the_first_skill() {
        assert_eq!(next_question(&skills(3), &[]), Some((key("s0"), Medium)));
    }

    #[test]
    fn a_right_medium_asks_hard_and_a_wrong_one_easy_on_the_same_skill() {
        let right = [slot(0, "s0", Medium, Graded, true)];
        assert_eq!(next_question(&skills(3), &right), Some((key("s0"), Hard)));
        // Partial counts as wrong.
        let wrong = [slot(0, "s0", Medium, Graded, false)];
        assert_eq!(next_question(&skills(3), &wrong), Some((key("s0"), Easy)));
    }

    #[test]
    fn a_skill_with_both_questions_moves_the_plan_on() {
        let slots = [
            slot(0, "s0", Medium, Graded, true),
            slot(1, "s0", Hard, Graded, false),
        ];
        assert_eq!(next_question(&skills(3), &slots), Some((key("s1"), Medium)));
    }

    #[test]
    fn a_pending_medium_is_skipped_and_the_skill_waits() {
        let slots = [slot(0, "s0", Medium, Pending, false)];
        assert_eq!(next_question(&skills(2), &slots), Some((key("s1"), Medium)));
        // Once every other skill is done, the plan is exhausted with s0 waiting.
        let slots = [
            slot(0, "s0", Medium, Pending, false),
            slot(1, "s1", Medium, Graded, true),
            slot(2, "s1", Hard, Graded, true),
        ];
        assert_eq!(next_question(&skills(2), &slots), None);
        // ... and it comes back as soon as the medium question is graded.
        let slots = [
            slot(0, "s0", Medium, Graded, true),
            slot(1, "s1", Medium, Graded, true),
            slot(2, "s1", Hard, Graded, true),
        ];
        assert_eq!(next_question(&skills(2), &slots), Some((key("s0"), Hard)));
    }

    #[test]
    fn a_voided_question_ends_the_skill() {
        let slots = [slot(0, "s0", Medium, Void, false)];
        assert_eq!(next_question(&skills(1), &slots), None);
    }

    #[test]
    fn retired_skills_are_not_asked() {
        let mut all = skills(2);
        all[0].status = SkillStatus::Retired;
        assert_eq!(next_question(&all, &[]), Some((key("s1"), Medium)));
    }

    #[test]
    fn the_last_skills_of_a_long_branch_get_the_medium_question_only() {
        // 7 skills: 2n - 12 = 2 are single, so s5 and s6.
        let all = skills(7);
        let mut slots: Vec<Slot> = Vec::new();
        for i in 0..5_u128 {
            let k = format!("s{i}");
            slots.push(slot(2 * i, &k, Medium, Graded, true));
            slots.push(slot(2 * i + 1, &k, Hard, Graded, true));
        }
        assert_eq!(next_question(&all, &slots), Some((key("s5"), Medium)));
        slots.push(slot(10, "s5", Medium, Graded, true));
        assert_eq!(next_question(&all, &slots), Some((key("s6"), Medium)));
        slots.push(slot(11, "s6", Medium, Graded, true));
        assert_eq!(next_question(&all, &slots), None);
        assert_eq!(placement(&all, &slots, &key("s5")), Placement::Placed(2));
    }

    #[test]
    fn a_branch_of_twelve_skills_or_more_asks_one_question_per_skill() {
        // The lesson rule saturates: no skill is left unplaced by a cap.
        let all = skills(14);
        let mut slots: Vec<Slot> = Vec::new();
        for i in 0..14_u128 {
            let k = format!("s{i}");
            assert_eq!(next_question(&all, &slots), Some((key(&k), Medium)));
            slots.push(slot(i, &k, Medium, Graded, true));
        }
        assert_eq!(next_question(&all, &slots), None);
        assert_eq!(placement(&all, &slots, &key("s13")), Placement::Placed(2));
    }

    #[test]
    fn questions_left_counts_the_plan_after_the_open_question() {
        let all = skills(2);
        let slots = [slot(0, "s0", Medium, Open, false)];
        // The follow-up of s0, then both questions of s1.
        assert_eq!(questions_left(&all, &slots), 3);
        let slots = [
            slot(0, "s0", Medium, Graded, true),
            slot(1, "s0", Hard, Open, false),
        ];
        assert_eq!(questions_left(&all, &slots), 2);
        let slots = [
            slot(0, "s0", Medium, Graded, true),
            slot(1, "s0", Hard, Graded, true),
            slot(2, "s1", Medium, Graded, false),
            slot(3, "s1", Easy, Open, false),
        ];
        assert_eq!(questions_left(&all, &slots), 0);
    }

    #[test]
    fn the_placement_follows_the_two_answers() {
        let all = skills(1);
        let cases = [
            (true, true, 3),
            (true, false, 2),
            (false, true, 1),
            (false, false, 0),
        ];
        for (medium_right, second_right, level) in cases {
            let second = if medium_right { Hard } else { Easy };
            let slots = [
                slot(0, "s0", Medium, Graded, medium_right),
                slot(1, "s0", second, Graded, second_right),
            ];
            assert_eq!(
                placement(&all, &slots, &key("s0")),
                Placement::Placed(level),
                "medium {medium_right}, second {second_right}"
            );
        }
    }

    #[test]
    fn a_pending_question_leaves_the_skill_under_evaluation_until_graded() {
        let all = skills(1);
        let pending_medium = [slot(0, "s0", Medium, Pending, false)];
        assert_eq!(
            placement(&all, &pending_medium, &key("s0")),
            Placement::UnderEvaluation
        );
        let pending_follow_up = [
            slot(0, "s0", Medium, Graded, true),
            slot(1, "s0", Hard, Pending, false),
        ];
        assert_eq!(
            placement(&all, &pending_follow_up, &key("s0")),
            Placement::UnderEvaluation
        );
    }

    #[test]
    fn a_medium_graded_after_the_session_ended_places_alone() {
        // Medium pending at the end, graded later, no follow-up was asked.
        let all = skills(2);
        let right = [slot(0, "s0", Medium, Graded, true)];
        assert_eq!(placement(&all, &right, &key("s0")), Placement::Placed(2));
        let wrong = [slot(0, "s0", Medium, Graded, false)];
        assert_eq!(placement(&all, &wrong, &key("s0")), Placement::Placed(0));
        // A follow-up that gave up counts as no follow-up.
        let void = [
            slot(0, "s0", Medium, Graded, true),
            slot(1, "s0", Hard, Void, false),
        ];
        assert_eq!(placement(&all, &void, &key("s0")), Placement::Placed(2));
    }

    #[test]
    fn nothing_to_place_on_without_a_graded_medium() {
        let all = skills(2);
        assert_eq!(placement(&all, &[], &key("s0")), Placement::Unplaced);
        let void = [slot(0, "s0", Medium, Void, false)];
        assert_eq!(placement(&all, &void, &key("s0")), Placement::Unplaced);
    }

    fn lvl(n: u8) -> SkillLevel {
        SkillLevel::new(n).expect("level")
    }

    #[test]
    fn a_first_diagnosis_sets_level_and_peak_and_never_lowers() {
        let mut s = skill("a", 0, 0);
        assert_eq!(placed_levels(&s, 3, true), (lvl(3), lvl(3)));
        s.level = lvl(2);
        s.peak_level = lvl(2);
        assert_eq!(placed_levels(&s, 0, true), (lvl(2), lvl(2)));
    }

    #[test]
    fn an_estimated_skill_takes_the_placement_even_when_lower() {
        let mut s = skill("a", 0, 3);
        s.estimated = true;
        s.peak_level = SkillLevel::ZERO;
        assert_eq!(placed_levels(&s, 1, false), (lvl(1), lvl(1)));
        assert_eq!(placed_levels(&s, 0, true), (lvl(0), lvl(0)));
    }

    #[test]
    fn a_repeated_diagnosis_only_restores_what_was_lost() {
        let mut s = skill("a", 0, 1);
        s.peak_level = lvl(3);
        // Demoted from 3 to 1: placement 3 restores it, placement 2 gives 2.
        assert_eq!(placed_levels(&s, 3, false), (lvl(3), lvl(3)));
        assert_eq!(placed_levels(&s, 2, false), (lvl(2), lvl(3)));
        assert_eq!(placed_levels(&s, 0, false), (lvl(1), lvl(3)));
        // Never above what was gained.
        s.peak_level = lvl(2);
        assert_eq!(placed_levels(&s, 3, false), (lvl(2), lvl(2)));
    }
}
