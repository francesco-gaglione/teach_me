//! Evidence and promotion (socratic mode, `docs/contracts/skills.md` §6, §7.1, §7.2).
//!
//! Pure functions over the evidence history of ONE skill. Demotion (§7.3), the
//! placement (§7.4) and topic completion (§8) live elsewhere; the evidence
//! model already carries `result = fail` so demotion can read the same history.

use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::ids::{AttemptId, EvidenceId, LessonId, ReviewCardId, TopicId};
use crate::learning::ExerciseKind;
use crate::skill::{SkillKey, SkillLevel};

/// Minimum distance between the two independent evidences (§7.1).
pub const INDEPENDENCE_GAP: Duration = Duration::hours(24);
/// Highest level that closed exercises, guided answers and the diagnosis can reach.
pub const CLOSED_OR_GUIDED_CAP: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceSource {
    Diagnostic,
    Exercise,
    FollowUp,
    SurpriseCheck,
    BranchAssessment,
    FinalAssessment,
    Review,
}

impl EvidenceSource {
    /// Checks are the sources where `partial` counts as failed.
    const fn is_check(self) -> bool {
        matches!(
            self,
            Self::SurpriseCheck | Self::BranchAssessment | Self::FinalAssessment
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceVerdict {
    Correct,
    Partial,
    Incorrect,
    /// Only for `EvidenceSource::Review`.
    Again,
}

/// The effect of an evidence on the levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceResult {
    Pass,
    Fail,
    Neutral,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recall {
    Unprompted,
    Guided,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExerciseClass {
    Open,
    Closed,
}

impl ExerciseClass {
    /// `None` for a flashcard: it creates no evidence.
    #[must_use]
    pub const fn of_exercise(kind: ExerciseKind) -> Option<Self> {
        match kind {
            ExerciseKind::QuizSingle
            | ExerciseKind::QuizMulti
            | ExerciseKind::FillBlank
            | ExerciseKind::OrderSteps => Some(Self::Closed),
            ExerciseKind::OpenAnswer => Some(Self::Open),
            ExerciseKind::Flashcard => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    Standard,
    EdgeCase,
    TeachBack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SessionKind {
    Lesson,
    Chat,
    Review,
}

/// Identity of a session: the lesson, or the tutor session of a chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SessionRef {
    pub kind: SessionKind,
    pub id: Uuid,
}

/// Effect of an answer on the levels. `None` means no evidence is created
/// (a review grade other than `again`, or a verdict that cannot come from the source).
///
/// `partial` is neutral while teaching (exercise, follow-up, diagnosis) and
/// fails in the checks (surprise, branch, final), §6.
#[must_use]
pub const fn result_for(
    source: EvidenceSource,
    verdict: EvidenceVerdict,
) -> Option<EvidenceResult> {
    use EvidenceResult::{Fail, Neutral, Pass};
    use EvidenceVerdict::{Again, Correct, Incorrect, Partial};
    match (source, verdict) {
        (EvidenceSource::Review, Again) => Some(Fail),
        (EvidenceSource::Review, _) | (_, Again) => None,
        (_, Correct) => Some(Pass),
        (s, Partial | Incorrect) if s.is_check() => Some(Fail),
        (_, Partial | Incorrect) => Some(Neutral),
    }
}

/// `Guided` after a re-prompt (`attempt_number` >= 2) or when the same session
/// already explained the skill, except for the checks: surprise-check and
/// assessment answers are ALWAYS unprompted (§7.8; they are never re-prompted
/// and the skill is "recalled" even when the whole assessment fails).
#[must_use]
pub const fn recall_for(
    source: EvidenceSource,
    attempt_number: u8,
    explained_in_session: bool,
) -> Recall {
    if source.is_check() {
        return Recall::Unprompted;
    }
    if attempt_number >= 2 || explained_in_session {
        Recall::Guided
    } else {
        Recall::Unprompted
    }
}

/// One piece of evidence on one skill: the fields the level rules read.
/// References (lesson, block, attempt...) belong to the persistence layer.
///
/// Build it with [`Evidence::new`], persistence included: the fields are public
/// only for reading, and `result` must stay the one derived by `result_for`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evidence {
    pub source: EvidenceSource,
    pub verdict: EvidenceVerdict,
    pub result: EvidenceResult,
    pub recall: Recall,
    pub exercise_class: ExerciseClass,
    pub probe: Probe,
    /// `None` only for reviews.
    pub session: Option<SessionRef>,
    pub created_at: OffsetDateTime,
}

impl Evidence {
    /// Derives `result` from source and verdict; `None` when no evidence exists.
    #[must_use]
    pub fn new(
        source: EvidenceSource,
        verdict: EvidenceVerdict,
        recall: Recall,
        exercise_class: ExerciseClass,
        probe: Probe,
        session: Option<SessionRef>,
        created_at: OffsetDateTime,
    ) -> Option<Self> {
        Some(Self {
            source,
            verdict,
            result: result_for(source, verdict)?,
            recall,
            exercise_class,
            probe,
            session,
            created_at,
        })
    }

    /// FSRS grades are self-assessments: they can lower a level, never raise it.
    fn can_promote(&self) -> bool {
        self.result == EvidenceResult::Pass && self.source != EvidenceSource::Review
    }

    /// Whether the evidence counts toward reaching `target`. Closed, guided and
    /// diagnostic evidence are capped at level 3, except that an open, unprompted
    /// diagnostic answer is a valid first check toward 4. Level 5 also needs
    /// a real probe.
    fn counts_toward(&self, target: u8) -> bool {
        if !self.can_promote() {
            return false;
        }
        if target > CLOSED_OR_GUIDED_CAP
            && (self.exercise_class == ExerciseClass::Closed || self.recall == Recall::Guided)
        {
            return false;
        }
        target < 5 || matches!(self.probe, Probe::EdgeCase | Probe::TeachBack)
    }
}

/// An [`Evidence`] as stored: the skill it is about, the references to where it
/// came from (all optional, none enforced as a foreign key so deleting a
/// lesson never deletes the history of a level) and the levels around it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceRecord {
    pub id: EvidenceId,
    pub topic_id: TopicId,
    pub skill_key: SkillKey,
    pub evidence: Evidence,
    pub lesson_id: Option<LessonId>,
    pub block_id: Option<String>,
    pub attempt_id: Option<AttemptId>,
    pub slot_id: Option<String>,
    pub card_id: Option<ReviewCardId>,
    pub level_before: SkillLevel,
    pub level_after: SkillLevel,
    /// The skill's `level_changed_at` before this evidence lowered its level;
    /// only meaningful when `level_after < level_before`. Kept so the undo of a
    /// review `again` can restore it (`reviews.md` §5).
    pub previous_level_changed_at: Option<OffsetDateTime>,
    /// The skill's `last_demoted_at` before this evidence lowered its level;
    /// same use as `previous_level_changed_at`.
    pub previous_last_demoted_at: Option<OffsetDateTime>,
}

impl EvidenceRecord {
    /// Whether this evidence lowered the skill's level.
    #[must_use]
    pub fn demoted(&self) -> bool {
        self.level_after < self.level_before
    }
}

/// Outcome of `promote`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Promotion {
    pub level: SkillLevel,
    /// Creation time of the evidence that completed the last promotion, the new
    /// `level_changed_at`; `None` when the level did not move.
    pub reached_at: Option<OffsetDateTime>,
}

/// Level reached by climbing from `current` with `history` (any order), never past
/// `target`. `since` is the skill's `level_changed_at`.
///
/// Evidence must be created strictly after `since`; the exception is diagnostic
/// evidence, which is recorded together with the placement that sets `since`
/// and counts as one evidence toward the next level (§7.4). Each promotion moves
/// `since` to its completing evidence, so no evidence is used twice. A level
/// already above `target` is kept, never lowered here.
///
/// Conservative readings where the contract is silent:
/// - evidence without a session cannot prove "different sessions";
/// - two diagnostic evidences never pair with each other (a repeated diagnosis
///   must not raise the level on its own, ticket 05);
/// - diagnostic evidence counts from `since` inclusive, so the use case must set
///   the `level_changed_at` of a placement equal to the `created_at` of its
///   diagnostic evidence; a diagnostic created before `since` is ignored.
#[must_use]
pub fn promote(
    current: SkillLevel,
    target: SkillLevel,
    since: Option<OffsetDateTime>,
    history: &[Evidence],
) -> Promotion {
    let mut ordered: Vec<&Evidence> = history.iter().collect();
    ordered.sort_by_key(|e| e.created_at);

    let mut level = current.get();
    let mut floor = since;
    let mut reached_at = None;
    while level < target.get() {
        let next = level + 1;
        let Some(done) = completing_evidence(&ordered, next, floor) else {
            break;
        };
        level = next;
        floor = Some(done);
        reached_at = Some(done);
    }
    Promotion {
        // `level` only grew from a valid level, up to `target` <= 5.
        level: SkillLevel::new(level).unwrap_or(current),
        reached_at,
    }
}

/// Creation time of the earliest evidence that completes an independent pair
/// for `next`, among the evidence after `floor`.
fn completing_evidence(
    ordered: &[&Evidence],
    next: u8,
    floor: Option<OffsetDateTime>,
) -> Option<OffsetDateTime> {
    let usable: Vec<&Evidence> = ordered
        .iter()
        .copied()
        .filter(|e| match floor {
            None => true,
            Some(f) => {
                e.created_at > f || (e.source == EvidenceSource::Diagnostic && e.created_at >= f)
            }
        })
        .filter(|e| e.counts_toward(next))
        .collect();
    for (j, later) in usable.iter().enumerate() {
        if usable[..j]
            .iter()
            .any(|earlier| independent(earlier, later, next))
        {
            return Some(later.created_at);
        }
    }
    None
}

/// `earlier` is not after `later`. Both already count toward `next`.
fn independent(earlier: &Evidence, later: &Evidence, next: u8) -> bool {
    let (Some(a), Some(b)) = (earlier.session, later.session) else {
        return false;
    };
    a != b
        && later.created_at - earlier.created_at >= INDEPENDENCE_GAP
        && (earlier.recall == Recall::Unprompted || later.recall == Recall::Unprompted)
        && !(earlier.source == EvidenceSource::Diagnostic
            && later.source == EvidenceSource::Diagnostic)
        && (next < 5
            || (earlier.probe != later.probe
                && matches!(earlier.probe, Probe::EdgeCase | Probe::TeachBack)
                && matches!(later.probe, Probe::EdgeCase | Probe::TeachBack)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use EvidenceSource as S;
    use EvidenceVerdict as V;
    use time::macros::datetime;

    fn t0() -> OffsetDateTime {
        datetime!(2026-01-01 08:00 UTC)
    }

    fn sess(n: u128) -> SessionRef {
        SessionRef {
            kind: SessionKind::Lesson,
            id: Uuid::from_u128(n),
        }
    }

    /// Passing, open, unprompted, standard evidence; tweak fields per test.
    fn pass(source: S, session: u128, at: OffsetDateTime) -> Evidence {
        Evidence::new(
            source,
            V::Correct,
            Recall::Unprompted,
            ExerciseClass::Open,
            Probe::Standard,
            Some(sess(session)),
            at,
        )
        .expect("correct answers always create evidence")
    }

    fn lvl(n: u8) -> SkillLevel {
        SkillLevel::new(n).expect("valid level")
    }

    fn climb(from: u8, target: u8, h: &[Evidence]) -> u8 {
        promote(lvl(from), lvl(target), None, h).level.get()
    }

    fn hours(n: i64) -> OffsetDateTime {
        t0() + Duration::hours(n)
    }

    #[test]
    fn two_passes_in_different_sessions_24h_apart_promote() {
        let h = [pass(S::Exercise, 1, t0()), pass(S::Exercise, 2, hours(24))];
        let p = promote(lvl(0), lvl(5), None, &h);
        assert_eq!(p.level, lvl(1));
        assert_eq!(p.reached_at, Some(hours(24)));
    }

    #[test]
    fn twenty_three_hours_fifty_nine_minutes_is_not_enough() {
        let almost = t0() + Duration::hours(23) + Duration::minutes(59);
        let h = [pass(S::Exercise, 1, t0()), pass(S::Exercise, 2, almost)];
        assert_eq!(climb(0, 5, &h), 0);
    }

    #[test]
    fn same_session_never_counts_twice_however_far_apart() {
        let h = [pass(S::Exercise, 1, t0()), pass(S::Exercise, 1, hours(48))];
        assert_eq!(climb(0, 5, &h), 0);
    }

    #[test]
    fn same_id_in_lesson_and_chat_are_different_sessions() {
        let mut chat = pass(S::Exercise, 1, hours(30));
        chat.session = Some(SessionRef {
            kind: SessionKind::Chat,
            id: Uuid::from_u128(1),
        });
        assert_eq!(climb(0, 5, &[pass(S::Exercise, 1, t0()), chat]), 1);
    }

    #[test]
    fn evidence_without_a_session_proves_nothing() {
        let mut orphan = pass(S::Exercise, 2, hours(30));
        orphan.session = None;
        assert_eq!(climb(0, 5, &[pass(S::Exercise, 1, t0()), orphan]), 0);
    }

    #[test]
    fn at_least_one_of_the_pair_must_be_unprompted() {
        let mut a = pass(S::Exercise, 1, t0());
        let mut b = pass(S::Exercise, 2, hours(24));
        a.recall = Recall::Guided;
        b.recall = Recall::Guided;
        assert_eq!(climb(0, 5, &[a.clone(), b.clone()]), 0);
        b.recall = Recall::Unprompted;
        assert_eq!(climb(0, 5, &[a, b]), 1);
    }

    #[test]
    fn evidence_before_level_changed_at_is_ignored() {
        let h = [pass(S::Exercise, 1, t0()), pass(S::Exercise, 2, hours(24))];
        let p = promote(lvl(0), lvl(5), Some(hours(1)), &h);
        assert_eq!(p.level, lvl(0));
        // Created exactly at level_changed_at is not "after" it either.
        let p = promote(lvl(0), lvl(5), Some(t0()), &h);
        assert_eq!(p.level, lvl(0));
    }

    #[test]
    fn a_promotion_consumes_its_evidence() {
        // Three passes spaced 24 h: the first two give level 1, the third alone nothing.
        let h = [
            pass(S::Exercise, 1, t0()),
            pass(S::Exercise, 2, hours(24)),
            pass(S::Exercise, 3, hours(48)),
        ];
        assert_eq!(climb(0, 5, &h), 1);
        let h = [
            pass(S::Exercise, 1, t0()),
            pass(S::Exercise, 2, hours(24)),
            pass(S::Exercise, 3, hours(48)),
            pass(S::Exercise, 4, hours(72)),
        ];
        assert_eq!(climb(0, 5, &h), 2);
    }

    #[test]
    fn history_order_does_not_matter() {
        let h = [pass(S::Exercise, 2, hours(24)), pass(S::Exercise, 1, t0())];
        assert_eq!(climb(0, 5, &h), 1);
    }

    #[test]
    fn promotion_stops_at_the_target() {
        let h: Vec<_> = (0..12_u8)
            .map(|i| pass(S::Exercise, u128::from(i) + 1, hours(25 * i64::from(i))))
            .collect();
        assert_eq!(climb(0, 2, &h), 2);
        assert_eq!(climb(2, 2, &h), 2);
        // A level already above the target is kept.
        assert_eq!(climb(5, 4, &h), 5);
    }

    #[test]
    fn only_passes_promote() {
        let mut a = pass(S::Exercise, 1, t0());
        let b = pass(S::Exercise, 2, hours(24));
        a.result = EvidenceResult::Neutral;
        assert_eq!(climb(0, 5, &[a.clone(), b.clone()]), 0);
        a.result = EvidenceResult::Fail;
        assert_eq!(climb(0, 5, &[a, b]), 0);
    }

    #[test]
    fn closed_exercises_stop_at_level_3() {
        let h: Vec<_> = (0..12_u8)
            .map(|i| {
                let mut e = pass(S::Exercise, u128::from(i) + 1, hours(25 * i64::from(i)));
                e.exercise_class = ExerciseClass::Closed;
                e
            })
            .collect();
        assert_eq!(climb(0, 5, &h), 3);
    }

    #[test]
    fn guided_answers_stop_at_level_3() {
        let guided = |n: u128, at| {
            let mut e = pass(S::FollowUp, n, at);
            e.recall = Recall::Guided;
            e
        };
        // Toward 3: one unprompted plus a guided one is enough.
        let h = [pass(S::FollowUp, 1, t0()), guided(2, hours(24))];
        assert_eq!(climb(2, 5, &h), 3);
        // Toward 4: a guided one does not count, even next to an unprompted one.
        assert_eq!(climb(3, 5, &h), 3);
        let h = [guided(1, t0()), guided(2, hours(24)), guided(3, hours(48))];
        assert_eq!(climb(3, 5, &h), 3);
    }

    #[test]
    fn one_closed_evidence_does_not_count_toward_4() {
        let a = pass(S::Exercise, 1, t0());
        let mut b = pass(S::Exercise, 2, hours(24));
        b.exercise_class = ExerciseClass::Closed;
        assert_eq!(climb(3, 5, &[a.clone(), b]), 3);
        let c = pass(S::Exercise, 3, hours(48));
        assert_eq!(climb(3, 5, &[a, c]), 4);
    }

    #[test]
    fn diagnostic_alone_cannot_pass_3() {
        let h = [
            pass(S::Diagnostic, 1, t0()),
            pass(S::Exercise, 2, hours(24)),
        ];
        // Open diagnostic + open exercise from 3: it does count as one check.
        assert_eq!(climb(3, 5, &h), 4);
        // Two diagnoses never promote each other.
        let h = [
            pass(S::Diagnostic, 1, t0()),
            pass(S::Diagnostic, 2, hours(48)),
        ];
        assert_eq!(climb(3, 5, &h), 3);
    }

    #[test]
    fn closed_diagnostic_answer_is_not_a_check_toward_4() {
        let mut d = pass(S::Diagnostic, 1, t0());
        d.exercise_class = ExerciseClass::Closed;
        let h = [d, pass(S::Exercise, 2, hours(24))];
        assert_eq!(climb(3, 5, &h), 3);
    }

    #[test]
    fn diagnostic_recorded_with_the_placement_still_counts() {
        let h = [
            pass(S::Diagnostic, 1, t0()),
            pass(S::Exercise, 2, hours(24)),
        ];
        // level_changed_at set by the placement at the same instant.
        let p = promote(lvl(3), lvl(5), Some(t0()), &h);
        assert_eq!(p.level, lvl(4));
        // An exercise at the same instant as level_changed_at would not.
        let h = [pass(S::Exercise, 1, t0()), pass(S::Exercise, 2, hours(24))];
        assert_eq!(promote(lvl(3), lvl(5), Some(t0()), &h).level, lvl(3));
    }

    #[test]
    fn fsrs_never_raises() {
        // Even a hand-built passing review is ignored.
        let mut a = pass(S::Exercise, 1, t0());
        let mut b = pass(S::Exercise, 2, hours(48));
        a.source = S::Review;
        b.source = S::Review;
        assert_eq!(climb(0, 5, &[a.clone(), b.clone()]), 0);
        // And it does not complete a pair with real evidence.
        assert_eq!(climb(0, 5, &[a, pass(S::Exercise, 3, hours(48))]), 0);
        assert_eq!(result_for(S::Review, V::Correct), None);
        assert_eq!(result_for(S::Review, V::Partial), None);
        assert_eq!(result_for(S::Review, V::Incorrect), None);
        assert_eq!(result_for(S::Review, V::Again), Some(EvidenceResult::Fail));
    }

    #[test]
    fn partial_is_neutral_while_teaching() {
        for s in [S::Exercise, S::FollowUp, S::Diagnostic] {
            assert_eq!(result_for(s, V::Partial), Some(EvidenceResult::Neutral));
            assert_eq!(result_for(s, V::Incorrect), Some(EvidenceResult::Neutral));
            assert_eq!(result_for(s, V::Correct), Some(EvidenceResult::Pass));
        }
    }

    #[test]
    fn partial_fails_in_the_checks() {
        for s in [S::SurpriseCheck, S::BranchAssessment, S::FinalAssessment] {
            assert_eq!(result_for(s, V::Partial), Some(EvidenceResult::Fail));
            assert_eq!(result_for(s, V::Incorrect), Some(EvidenceResult::Fail));
            assert_eq!(result_for(s, V::Correct), Some(EvidenceResult::Pass));
        }
        assert_eq!(result_for(S::Exercise, V::Again), None);
    }

    #[test]
    fn recall_is_guided_after_a_reprompt_or_an_explanation() {
        assert_eq!(recall_for(S::Exercise, 1, false), Recall::Unprompted);
        assert_eq!(recall_for(S::Exercise, 2, false), Recall::Guided);
        assert_eq!(recall_for(S::Exercise, 4, false), Recall::Guided);
        assert_eq!(recall_for(S::Exercise, 1, true), Recall::Guided);
    }

    #[test]
    fn surprise_and_assessment_correct_answers_are_unprompted_recall() {
        // Correct answers of a failed assessment keep their pass result and
        // their unprompted recall: they promote even though the whole fails.
        for s in [S::SurpriseCheck, S::BranchAssessment, S::FinalAssessment] {
            let right = Evidence::new(
                s,
                V::Correct,
                recall_for(s, 1, false),
                ExerciseClass::Open,
                Probe::Standard,
                Some(sess(1)),
                t0(),
            )
            .expect("evidence");
            assert_eq!(right.recall, Recall::Unprompted);
            assert_eq!(right.result, EvidenceResult::Pass);
            // Counts toward 4 (open, unprompted) with a second independent one.
            let h = [right, pass(S::Exercise, 2, hours(24))];
            assert_eq!(climb(3, 5, &h), 4);
        }
    }

    #[test]
    fn explanation_in_the_same_session_does_not_guide_a_check() {
        for s in [S::SurpriseCheck, S::BranchAssessment, S::FinalAssessment] {
            assert_eq!(recall_for(s, 1, true), Recall::Unprompted);
        }
        // An exercise in the same situation is guided.
        assert_eq!(recall_for(S::Exercise, 1, true), Recall::Guided);
    }

    #[test]
    fn diagnostic_before_level_changed_at_is_ignored() {
        let h = [
            pass(S::Diagnostic, 1, t0()),
            pass(S::Exercise, 2, hours(24)),
        ];
        assert_eq!(promote(lvl(3), lvl(5), Some(hours(1)), &h).level, lvl(3));
    }

    #[test]
    fn repeated_diagnosis_then_a_later_pass_promotes_once() {
        let h = [
            pass(S::Diagnostic, 1, t0()),
            pass(S::Diagnostic, 2, hours(48)),
            pass(S::Exercise, 3, hours(100)),
        ];
        let p = promote(lvl(3), lvl(5), None, &h);
        assert_eq!(p.level, lvl(4));
        assert_eq!(p.reached_at, Some(hours(100)));
    }

    #[test]
    fn level_5_with_two_teach_backs_does_not_promote() {
        let mut a = pass(S::SurpriseCheck, 1, t0());
        let mut b = pass(S::SurpriseCheck, 2, hours(24));
        a.probe = Probe::TeachBack;
        b.probe = Probe::TeachBack;
        assert_eq!(climb(4, 5, &[a, b]), 4);
    }

    #[test]
    fn multi_level_promotion_enforces_the_gap_per_level() {
        let mk = |gap: i64| {
            [
                pass(S::Exercise, 1, hours(0)),
                pass(S::Exercise, 2, hours(24)),
                pass(S::Exercise, 3, hours(30)),
                pass(S::Exercise, 4, hours(24 + gap)),
            ]
        };
        // Second pair 30 h / 47 h is 17 h apart: only level 1.
        assert_eq!(climb(0, 5, &mk(23)), 1);
        // Second pair 30 h / 48 h is 18 h apart: still level 1.
        assert_eq!(climb(0, 5, &mk(24)), 1);
        // Level 2 needs two passes after 24 h that are 24 h apart.
        let h = [
            pass(S::Exercise, 1, hours(0)),
            pass(S::Exercise, 2, hours(24)),
            pass(S::Exercise, 3, hours(30)),
            pass(S::Exercise, 4, hours(54)),
        ];
        assert_eq!(climb(0, 5, &h), 2);
        let h = [
            pass(S::Exercise, 1, hours(0)),
            pass(S::Exercise, 2, hours(24)),
            pass(S::Exercise, 3, hours(30)),
            pass(S::Exercise, 4, hours(53)),
        ];
        assert_eq!(climb(0, 5, &h), 1);
    }

    #[test]
    fn level_5_needs_edge_case_and_teach_back() {
        let mut a = pass(S::SurpriseCheck, 1, t0());
        let mut b = pass(S::SurpriseCheck, 2, hours(24));
        a.probe = Probe::EdgeCase;
        b.probe = Probe::TeachBack;
        assert_eq!(climb(4, 5, &[a.clone(), b.clone()]), 5);
        // Order of the two probes does not matter.
        assert_eq!(climb(4, 5, &[b.clone(), a.clone()]), 5);
        // Same probe twice, or a standard one, is not enough.
        b.probe = Probe::EdgeCase;
        assert_eq!(climb(4, 5, &[a.clone(), b.clone()]), 4);
        b.probe = Probe::Standard;
        assert_eq!(climb(4, 5, &[a, b]), 4);
    }

    #[test]
    fn level_5_requires_target_5() {
        let mut a = pass(S::SurpriseCheck, 1, t0());
        let mut b = pass(S::SurpriseCheck, 2, hours(24));
        a.probe = Probe::EdgeCase;
        b.probe = Probe::TeachBack;
        assert_eq!(climb(4, 4, &[a, b]), 4);
    }

    #[test]
    fn standard_probe_is_fine_below_level_5() {
        let h = [pass(S::Exercise, 1, t0()), pass(S::Exercise, 2, hours(24))];
        assert_eq!(climb(3, 5, &h), 4);
    }

    #[test]
    fn exercise_classes() {
        assert_eq!(
            ExerciseClass::of_exercise(ExerciseKind::QuizSingle),
            Some(ExerciseClass::Closed)
        );
        assert_eq!(
            ExerciseClass::of_exercise(ExerciseKind::OrderSteps),
            Some(ExerciseClass::Closed)
        );
        assert_eq!(
            ExerciseClass::of_exercise(ExerciseKind::OpenAnswer),
            Some(ExerciseClass::Open)
        );
        assert_eq!(ExerciseClass::of_exercise(ExerciseKind::Flashcard), None);
    }
}
