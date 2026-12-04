//! The single next step of a topic (socratic mode, `docs/contracts/skills.md` §9).
//!
//! Pure: the use case gathers the state (skills, due reviews, running jobs) and
//! the clock, and this module decides. It is the one source of truth for the
//! path; `check_action` refuses what lies outside it.

use time::OffsetDateTime;

use crate::completion::{AssessmentRetry, TopicCompletion, all_at_target, assessment_retry};
use crate::ids::{JobId, LessonId};
use crate::skill::{BranchStatus, Skill, SkillBranch, SkillKey, SkillStatus, TargetLevel};
use crate::topic::{CheckVia, SkillsState, TopicMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextStepKind {
    ConfirmSkills,
    Reviews,
    Recheck,
    Diagnostic,
    Lesson,
    BranchAssessment,
    FinalAssessment,
    Wait,
    Completed,
    Unguided,
}

impl NextStepKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ConfirmSkills => "confirm_skills",
            Self::Reviews => "reviews",
            Self::Recheck => "recheck",
            Self::Diagnostic => "diagnostic",
            Self::Lesson => "lesson",
            Self::BranchAssessment => "branch_assessment",
            Self::FinalAssessment => "final_assessment",
            Self::Wait => "wait",
            Self::Completed => "completed",
            Self::Unguided => "unguided",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextStepReason {
    SkillsToConfirm,
    SkillsGenerating,
    ReviewsDue,
    RecheckDue,
    BranchStart,
    /// A diagnostic whose branch has skills still estimated by the backfill.
    EstimatesToConfirm,
    SkillsBelowTarget,
    BranchReady,
    TopicReady,
    LessonGenerating,
    AssessmentCooldown,
    NeedsRecheck,
    AllDone,
    StandardMode,
}

impl NextStepReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SkillsToConfirm => "skills_to_confirm",
            Self::SkillsGenerating => "skills_generating",
            Self::ReviewsDue => "reviews_due",
            Self::RecheckDue => "recheck_due",
            Self::BranchStart => "branch_start",
            Self::EstimatesToConfirm => "estimates_to_confirm",
            Self::SkillsBelowTarget => "skills_below_target",
            Self::BranchReady => "branch_ready",
            Self::TopicReady => "topic_ready",
            Self::LessonGenerating => "lesson_generating",
            Self::AssessmentCooldown => "assessment_cooldown",
            Self::NeedsRecheck => "needs_recheck",
            Self::AllDone => "all_done",
            Self::StandardMode => "standard_mode",
        }
    }
}

impl NextStepKind {
    /// Parses the wire name; `None` for anything the contract does not list.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "confirm_skills" => Self::ConfirmSkills,
            "reviews" => Self::Reviews,
            "recheck" => Self::Recheck,
            "diagnostic" => Self::Diagnostic,
            "lesson" => Self::Lesson,
            "branch_assessment" => Self::BranchAssessment,
            "final_assessment" => Self::FinalAssessment,
            "wait" => Self::Wait,
            "completed" => Self::Completed,
            "unguided" => Self::Unguided,
            _ => return None,
        })
    }

    /// Whether `start` can ever begin it (`skills.md` §10 check 1): the
    /// other kinds are screens or waits, not actions.
    #[must_use]
    pub const fn is_startable(self) -> bool {
        matches!(
            self,
            Self::Recheck
                | Self::Diagnostic
                | Self::Lesson
                | Self::BranchAssessment
                | Self::FinalAssessment
        )
    }
}

const BOTH: &[CheckVia] = &[CheckVia::Chat, CheckVia::Lesson];
const CHAT_ONLY: &[CheckVia] = &[CheckVia::Chat];
const LESSON_ONLY: &[CheckVia] = &[CheckVia::Lesson];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextStep {
    pub kind: NextStepKind,
    pub reason: NextStepReason,
    pub branch_key: Option<SkillKey>,
    /// Only for `recheck`.
    pub skill_key: Option<SkillKey>,
    /// Lesson already generated and not completed, to continue.
    pub lesson_id: Option<LessonId>,
    /// Job to wait for when `kind = wait`.
    pub job_id: Option<JobId>,
    /// End of the cooldown when `kind = wait`.
    pub available_at: Option<OffsetDateTime>,
    /// Reviews due when `kind = reviews`.
    pub due_count: Option<u32>,
    /// The possible modes (§9).
    pub via: &'static [CheckVia],
    /// The last choice, only when it is one of `via` (narrowest reading:
    /// the contract does not say what a step with a single mode carries).
    pub default_via: Option<CheckVia>,
}

/// Scope of an assessment: one branch, or the whole topic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssessmentScope {
    Branch(SkillKey),
    Final,
}

/// A failed assessment, to compute its cooldown (§7.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedAssessment {
    pub scope: AssessmentScope,
    pub ended_at: OffsetDateTime,
}

/// Kind of a lesson (`lessons.md` §2: `lesson` | `diagnostic` |
/// `branch_assessment` | `final_assessment`). No domain enum for it existed
/// when this was written; unify when the lesson entity gains one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenLessonKind {
    Learning,
    Diagnostic,
    BranchAssessment,
    FinalAssessment,
}

/// A generated lesson not yet completed. `branch_key` is `None` for the final
/// assessment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenLesson {
    pub branch_key: Option<SkillKey>,
    pub kind: OpenLessonKind,
    pub lesson_id: LessonId,
    /// Decides the winner when several lessons match a step: the most recent.
    pub created_at: OffsetDateTime,
}

/// Everything the decision reads. Built by the use case.
#[derive(Debug, Clone)]
pub struct NextStepInput<'a> {
    pub mode: TopicMode,
    pub skills_state: SkillsState,
    /// Job generating the decomposition, if any, for `wait`.
    pub decomposition_job: Option<JobId>,
    pub completion: TopicCompletion,
    pub target: TargetLevel,
    /// In position order.
    pub branches: &'a [SkillBranch],
    /// Reviews of this topic due now.
    pub reviews_due: u32,
    /// A `lesson_generation` job in progress for the topic.
    pub lesson_generation: Option<JobId>,
    pub failed_assessments: &'a [FailedAssessment],
    pub open_lessons: &'a [OpenLesson],
    pub last_check_via: Option<CheckVia>,
    pub now: OffsetDateTime,
}

/// The topic has no active skill, so no step can be computed (it never
/// completes either, §8).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the topic has no active skill")]
pub struct NoActiveSkills;

fn step(kind: NextStepKind, reason: NextStepReason, via: &'static [CheckVia]) -> NextStep {
    NextStep {
        kind,
        reason,
        branch_key: None,
        skill_key: None,
        lesson_id: None,
        job_id: None,
        available_at: None,
        due_count: None,
        via,
        default_via: None,
    }
}

fn active(branch: &SkillBranch) -> impl Iterator<Item = &Skill> {
    branch
        .skills
        .iter()
        .filter(|s| s.status == SkillStatus::Active)
}

/// Computes the next step: the first rule of §9 that applies wins.
pub fn next_step(input: &NextStepInput<'_>) -> Result<NextStep, NoActiveSkills> {
    // Standard mode: no path, nothing is blocked.
    if input.mode == TopicMode::Standard {
        return Ok(step(
            NextStepKind::Unguided,
            NextStepReason::StandardMode,
            &[],
        ));
    }

    // 1. Decomposition. `None` is a ready topic awaiting the backfill, which the
    // API starts: to the learner it is the same wait.
    match input.skills_state {
        SkillsState::None | SkillsState::Generating => {
            let mut s = step(NextStepKind::Wait, NextStepReason::SkillsGenerating, &[]);
            s.job_id = input.decomposition_job;
            return Ok(s);
        }
        SkillsState::Proposed => {
            return Ok(step(
                NextStepKind::ConfirmSkills,
                NextStepReason::SkillsToConfirm,
                &[],
            ));
        }
        SkillsState::Confirmed => {}
    }

    // 2. Reviews of the topic.
    if input.reviews_due > 0 {
        let mut s = step(NextStepKind::Reviews, NextStepReason::ReviewsDue, &[]);
        s.due_count = Some(input.reviews_due);
        return Ok(s);
    }

    // The input order is not trusted: branches are walked by `position`.
    let mut ordered: Vec<&SkillBranch> = input.branches.iter().collect();
    ordered.sort_by_key(|b| b.position);

    // 3. Recheck already past, the oldest due date first (as §7.7); on equal
    // dates, branch position then skill position.
    let due = ordered
        .iter()
        .flat_map(|b| active(b).map(move |s| (b.position, s)))
        .filter_map(|(bp, s)| {
            s.recheck_due_at
                .filter(|at| *at <= input.now)
                .map(|at| (at, bp, s))
        })
        .min_by_key(|(at, bp, s)| (*at, *bp, s.position))
        .map(|(at, _, s)| (at, s));
    if let Some((_, skill)) = due {
        let mut s = step(NextStepKind::Recheck, NextStepReason::RecheckDue, CHAT_ONLY);
        s.branch_key = Some(skill.branch_key.clone());
        s.skill_key = Some(skill.key.clone());
        s.default_via = default_via(input, CHAT_ONLY);
        return Ok(s);
    }

    // 4. A lesson is being generated.
    if let Some(job) = &input.lesson_generation {
        let mut s = step(NextStepKind::Wait, NextStepReason::LessonGenerating, &[]);
        s.job_id = Some(*job);
        return Ok(s);
    }

    // 5. Done.
    if input.completion == TopicCompletion::Completed {
        return Ok(step(NextStepKind::Completed, NextStepReason::AllDone, &[]));
    }

    let target = input.target.level();

    // 6. Current branch: the first with an active skill below target, or not
    // yet passed. Narrowest reading: a branch with no active skill is skipped
    // even when it is not passed (nothing to diagnose, teach or assess).
    let current = ordered.iter().copied().find(|b| {
        let has_active = active(b).next().is_some();
        has_active && (b.status != BranchStatus::Passed || active(b).any(|s| s.level < target))
    });
    if let Some(branch) = current {
        return Ok(branch_step(input, branch));
    }

    final_step(input)
}

/// Latest failed assessment of the scope: it alone sets the cooldown.
fn latest_failure(input: &NextStepInput<'_>, scope: &AssessmentScope) -> Option<OffsetDateTime> {
    input
        .failed_assessments
        .iter()
        .filter(|f| &f.scope == scope)
        .map(|f| f.ended_at)
        .max()
}

/// Whether the final assessment can be started now (`skills.md` §3, §7.8);
/// reviews due are ignored on purpose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinalAvailability {
    Locked,
    Available,
    Cooldown { available_at: OffsetDateTime },
}

/// The one rule behind `SkillMap.final_assessment.status` and the standard
/// mode's `start`: every active skill at target and, in socratic mode, every
/// branch with an active skill passed, then the cooldown of the last failed
/// final assessment. `skills_confirmed` is false while the map is not the
/// confirmed one (socratic only: standard mode needs no confirmation).
#[must_use]
pub fn final_availability(
    mode: TopicMode,
    skills_confirmed: bool,
    branches: &[SkillBranch],
    target: TargetLevel,
    failed: &[FailedAssessment],
    now: OffsetDateTime,
) -> FinalAvailability {
    let socratic = mode == TopicMode::Socratic;
    if socratic && !skills_confirmed {
        return FinalAvailability::Locked;
    }
    let all_skills: Vec<Skill> = branches.iter().flat_map(active).cloned().collect();
    if !all_at_target(&all_skills, target.level()) {
        return FinalAvailability::Locked;
    }
    if socratic
        && branches
            .iter()
            .any(|b| active(b).next().is_some() && b.status != BranchStatus::Passed)
    {
        return FinalAvailability::Locked;
    }
    let latest = failed
        .iter()
        .filter(|f| f.scope == AssessmentScope::Final)
        .map(|f| f.ended_at)
        .max();
    match latest.map(|ended| assessment_retry(&all_skills, target.level(), ended, now)) {
        Some(AssessmentRetry::CoolingDown { available_at }) => {
            FinalAvailability::Cooldown { available_at }
        }
        _ => FinalAvailability::Available,
    }
}

/// Rule 6 for the current branch.
fn branch_step(input: &NextStepInput<'_>, branch: &SkillBranch) -> NextStep {
    let target = input.target.level();
    let skills: Vec<Skill> = active(branch).cloned().collect();
    let diagnosis_pending = matches!(
        branch.status,
        BranchStatus::NotStarted | BranchStatus::Diagnosing
    ) || skills.iter().any(|s| s.estimated);
    // Without a failed assessment, "retry" reduces to "unlocked?": below target
    // or ready. With one, `assessment_retry` also covers the 24 h cooldown.
    let retry = match latest_failure(input, &AssessmentScope::Branch(branch.key.clone())) {
        Some(ended_at) => assessment_retry(&skills, target, ended_at, input.now),
        None if all_at_target(&skills, target) => AssessmentRetry::Ready,
        None => AssessmentRetry::SkillsBelowTarget,
    };
    let (mut s, lesson_kind) = if diagnosis_pending && branch.status != BranchStatus::Passed {
        // §9 rule 6: estimated skills (an existing topic after the backfill)
        // are confirmed by the diagnostic, which says so.
        let reason = if skills.iter().any(|s| s.estimated) {
            NextStepReason::EstimatesToConfirm
        } else {
            NextStepReason::BranchStart
        };
        (
            step(NextStepKind::Diagnostic, reason, BOTH),
            OpenLessonKind::Diagnostic,
        )
    } else {
        match retry {
            AssessmentRetry::SkillsBelowTarget => (
                step(
                    NextStepKind::Lesson,
                    NextStepReason::SkillsBelowTarget,
                    LESSON_ONLY,
                ),
                OpenLessonKind::Learning,
            ),
            AssessmentRetry::CoolingDown { available_at } => {
                let mut w = step(NextStepKind::Wait, NextStepReason::AssessmentCooldown, &[]);
                w.available_at = Some(available_at);
                w.branch_key = Some(branch.key.clone());
                return w;
            }
            AssessmentRetry::Ready => (
                step(
                    NextStepKind::BranchAssessment,
                    NextStepReason::BranchReady,
                    BOTH,
                ),
                OpenLessonKind::BranchAssessment,
            ),
        }
    };
    s.branch_key = Some(branch.key.clone());
    s.lesson_id = open_lesson(input, Some(&branch.key), lesson_kind);
    s.default_via = default_via(input, s.via);
    s
}

/// Rule 7: every branch is passed.
fn final_step(input: &NextStepInput<'_>) -> Result<NextStep, NoActiveSkills> {
    let target = input.target.level();
    let all_skills: Vec<Skill> = input.branches.iter().flat_map(active).cloned().collect();
    if !all_at_target(&all_skills, target) {
        return Err(NoActiveSkills);
    }
    if let Some(ended_at) = latest_failure(input, &AssessmentScope::Final) {
        // `SkillsBelowTarget` cannot happen: every skill is at target.
        if let AssessmentRetry::CoolingDown { available_at } =
            assessment_retry(&all_skills, target, ended_at, input.now)
        {
            let mut w = step(NextStepKind::Wait, NextStepReason::AssessmentCooldown, &[]);
            w.available_at = Some(available_at);
            return Ok(w);
        }
    }
    let reason = if input.completion == TopicCompletion::NeedsRecheck {
        NextStepReason::NeedsRecheck
    } else {
        NextStepReason::TopicReady
    };
    let mut s = step(NextStepKind::FinalAssessment, reason, BOTH);
    s.lesson_id = open_lesson(input, None, OpenLessonKind::FinalAssessment);
    s.default_via = default_via(input, BOTH);
    Ok(s)
}

fn default_via(input: &NextStepInput<'_>, via: &[CheckVia]) -> Option<CheckVia> {
    input.last_check_via.filter(|v| via.contains(v))
}

/// The open lesson matching the step: same branch and same kind, so a leftover
/// lesson of another kind is never offered. Several matches: the most recently
/// created wins; on equal dates the later one in the input.
fn open_lesson(
    input: &NextStepInput<'_>,
    branch: Option<&SkillKey>,
    kind: OpenLessonKind,
) -> Option<LessonId> {
    input
        .open_lessons
        .iter()
        .filter(|l| {
            l.kind == kind
                && (l.branch_key.as_ref() == branch
                    // Interim rule until lessons store their branch (issue
                    // #15): a learning lesson with no branch is offered on a
                    // lesson step of any branch.
                    || (kind == OpenLessonKind::Learning
                        && l.branch_key.is_none()
                        && branch.is_some()))
        })
        .max_by_key(|l| l.created_at)
        .map(|l| l.lesson_id)
}

/// An action the learner asks to start (`POST /topics/{id}/next-step/start`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestedAction {
    pub kind: NextStepKind,
    pub branch_key: Option<SkillKey>,
    pub via: Option<CheckVia>,
}

/// Why an action was refused. The API maps both to `409 not_next_step`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ActionRefusal {
    #[error("the requested action is not the next step")]
    NotNextStep,
    #[error("the requested mode is not offered by the next step")]
    ViaNotOffered,
}

/// Whether `action` is on the path. Standard mode has no path: anything goes
/// (the API narrows it to the final assessment, §10).
pub fn check_action(
    mode: TopicMode,
    step: &NextStep,
    action: &RequestedAction,
) -> Result<(), ActionRefusal> {
    if mode == TopicMode::Standard {
        return Ok(());
    }
    if action.kind != step.kind || action.branch_key != step.branch_key {
        return Err(ActionRefusal::NotNextStep);
    }
    if action.via.is_some_and(|v| !step.via.contains(&v)) {
        return Err(ActionRefusal::ViaNotOffered);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::completion::ASSESSMENT_COOLDOWN;
    use crate::skill::SkillLevel;
    use time::Duration;
    use time::macros::datetime;
    use uuid::Uuid;

    const NOW: OffsetDateTime = datetime!(2026-11-29 12:00 UTC);

    fn key(s: &str) -> SkillKey {
        SkillKey::parse(s).expect("key")
    }
    fn job(n: u128) -> JobId {
        JobId::new(Uuid::from_u128(n))
    }
    fn lesson(n: u128) -> LessonId {
        LessonId::new(Uuid::from_u128(n))
    }

    fn skill(branch: &str, i: u32, level: u8) -> Skill {
        let l = SkillLevel::new(level).expect("level");
        Skill {
            key: key(&format!("{branch}_s{i}")),
            branch_key: key(branch),
            name: format!("s{i}"),
            description: String::new(),
            position: i,
            status: SkillStatus::Active,
            level: l,
            peak_level: l,
            estimated: false,
            last_checked_at: None,
            level_changed_at: None,
            recheck_due_at: None,
            last_demoted_at: None,
        }
    }

    /// A branch with one skill per given level.
    fn branch(k: &str, pos: u32, status: BranchStatus, levels: &[u8]) -> SkillBranch {
        SkillBranch {
            key: key(k),
            name: k.into(),
            position: pos,
            status,
            skills: levels
                .iter()
                .enumerate()
                .map(|(i, l)| skill(k, u32::try_from(i).expect("small"), *l))
                .collect(),
        }
    }

    /// Owned state with socratic, confirmed, quiet defaults; tweak fields, then
    /// `step()` or `input()`.
    struct Fx {
        mode: TopicMode,
        skills_state: SkillsState,
        completion: TopicCompletion,
        branches: Vec<SkillBranch>,
        reviews_due: u32,
        lesson_generation: Option<JobId>,
        failed: Vec<FailedAssessment>,
        open: Vec<OpenLesson>,
        last_check_via: Option<CheckVia>,
        target: TargetLevel,
    }

    impl Fx {
        fn new(branches: Vec<SkillBranch>) -> Self {
            Self {
                mode: TopicMode::Socratic,
                skills_state: SkillsState::Confirmed,
                completion: TopicCompletion::InProgress,
                branches,
                reviews_due: 0,
                lesson_generation: None,
                failed: vec![],
                open: vec![],
                last_check_via: None,
                target: TargetLevel::Four,
            }
        }
        fn input(&self) -> NextStepInput<'_> {
            NextStepInput {
                mode: self.mode,
                skills_state: self.skills_state,
                decomposition_job: Some(job(1)),
                completion: self.completion,
                target: self.target,
                branches: &self.branches,
                reviews_due: self.reviews_due,
                lesson_generation: self.lesson_generation,
                failed_assessments: &self.failed,
                open_lessons: &self.open,
                last_check_via: self.last_check_via,
                now: NOW,
            }
        }
        fn step(&self) -> NextStep {
            next_step(&self.input()).expect("step")
        }
    }

    use BranchStatus::{AssessmentReady, Diagnosing, Learning, NotStarted, Passed};

    fn kr(s: &NextStep) -> (NextStepKind, NextStepReason) {
        (s.kind, s.reason)
    }

    #[test]
    fn rule1_proposed_asks_for_confirmation() {
        let mut fx = Fx::new(vec![branch("a", 0, NotStarted, &[0])]);
        fx.skills_state = SkillsState::Proposed;
        let s = fx.step();
        assert_eq!(
            kr(&s),
            (NextStepKind::ConfirmSkills, NextStepReason::SkillsToConfirm)
        );
        assert_eq!(s.via, []);
    }

    #[test]
    fn rule1_generating_or_missing_waits_with_the_job() {
        for state in [SkillsState::Generating, SkillsState::None] {
            let mut fx = Fx::new(vec![]);
            fx.skills_state = state;
            let s = fx.step();
            assert_eq!(
                kr(&s),
                (NextStepKind::Wait, NextStepReason::SkillsGenerating)
            );
            assert_eq!(s.job_id, Some(job(1)));
        }
    }

    #[test]
    fn rule1_beats_due_reviews() {
        let mut fx = Fx::new(vec![]);
        fx.skills_state = SkillsState::Proposed;
        fx.reviews_due = 3;
        assert_eq!(fx.step().kind, NextStepKind::ConfirmSkills);
    }

    #[test]
    fn rule6_diagnostic_when_branch_not_diagnosed() {
        for status in [NotStarted, Diagnosing] {
            let mut fx = Fx::new(vec![branch("a", 0, status, &[0, 1])]);
            fx.last_check_via = Some(CheckVia::Lesson);
            let s = fx.step();
            assert_eq!(
                kr(&s),
                (NextStepKind::Diagnostic, NextStepReason::BranchStart)
            );
            assert_eq!(s.branch_key, Some(key("a")));
            assert_eq!(s.via, &[CheckVia::Chat, CheckVia::Lesson]);
            assert_eq!(s.default_via, Some(CheckVia::Lesson));
        }
    }

    #[test]
    fn rule6_diagnostic_again_when_a_skill_is_estimated() {
        let mut b = branch("a", 0, Learning, &[3, 4]);
        b.skills[0].estimated = true;
        assert_eq!(Fx::new(vec![b]).step().kind, NextStepKind::Diagnostic);
    }

    #[test]
    fn rule6_lesson_while_a_skill_is_below_target() {
        let mut fx = Fx::new(vec![branch("a", 0, Learning, &[4, 2])]);
        fx.open.push(OpenLesson {
            branch_key: Some(key("a")),
            kind: OpenLessonKind::Learning,
            lesson_id: lesson(7),
            created_at: NOW,
        });
        fx.last_check_via = Some(CheckVia::Chat);
        let s = fx.step();
        assert_eq!(
            kr(&s),
            (NextStepKind::Lesson, NextStepReason::SkillsBelowTarget)
        );
        assert_eq!(s.via, &[CheckVia::Lesson]);
        assert_eq!(s.lesson_id, Some(lesson(7)));
        assert_eq!(s.default_via, None);
    }

    #[test]
    fn rule6_branch_assessment_when_all_at_target() {
        let fx = Fx::new(vec![branch("a", 0, AssessmentReady, &[4, 5])]);
        let s = fx.step();
        assert_eq!(
            kr(&s),
            (NextStepKind::BranchAssessment, NextStepReason::BranchReady)
        );
        assert_eq!(s.branch_key, Some(key("a")));
        assert_eq!(s.via.len(), 2);
        assert_eq!(s.default_via, None);
        let mut fx = fx;
        fx.last_check_via = Some(CheckVia::Chat);
        assert_eq!(fx.step().default_via, Some(CheckVia::Chat));
    }

    #[test]
    fn rule6_branch_assessment_cooldown_waits() {
        let mut fx = Fx::new(vec![branch("a", 0, AssessmentReady, &[4])]);
        let ended = NOW - Duration::hours(2);
        fx.failed.push(FailedAssessment {
            scope: AssessmentScope::Branch(key("a")),
            ended_at: ended,
        });
        let s = fx.step();
        assert_eq!(
            kr(&s),
            (NextStepKind::Wait, NextStepReason::AssessmentCooldown)
        );
        assert_eq!(s.available_at, Some(ended + ASSESSMENT_COOLDOWN));
    }

    #[test]
    fn rule6_current_branch_is_the_first_unfinished_one() {
        let fx = Fx::new(vec![
            branch("a", 0, Passed, &[4]),
            branch("b", 1, Learning, &[1]),
            branch("c", 2, NotStarted, &[0]),
        ]);
        let s = fx.step();
        assert_eq!(
            (s.kind, s.branch_key),
            (NextStepKind::Lesson, Some(key("b")))
        );
    }

    #[test]
    fn rule6_passed_branch_with_a_demoted_skill_comes_back_first() {
        let fx = Fx::new(vec![
            branch("a", 0, Passed, &[3]),
            branch("b", 1, NotStarted, &[0]),
        ]);
        let s = fx.step();
        assert_eq!(
            (s.kind, s.branch_key),
            (NextStepKind::Lesson, Some(key("a")))
        );
    }

    #[test]
    fn rule7_final_assessment_when_every_branch_passed() {
        let mut fx = Fx::new(vec![
            branch("a", 0, Passed, &[4]),
            branch("b", 1, Passed, &[5]),
        ]);
        let s = fx.step();
        assert_eq!(
            kr(&s),
            (NextStepKind::FinalAssessment, NextStepReason::TopicReady)
        );
        assert_eq!(s.branch_key, None);
        fx.completion = TopicCompletion::NeedsRecheck;
        assert_eq!(fx.step().reason, NextStepReason::NeedsRecheck);
    }

    #[test]
    fn rule7_cooldown_waits() {
        let mut fx = Fx::new(vec![branch("a", 0, Passed, &[4])]);
        fx.failed.push(FailedAssessment {
            scope: AssessmentScope::Final,
            ended_at: NOW - Duration::hours(25),
        });
        assert_eq!(fx.step().kind, NextStepKind::FinalAssessment);
        fx.failed[0].ended_at = NOW - Duration::hours(1);
        assert_eq!(fx.step().reason, NextStepReason::AssessmentCooldown);
    }

    #[test]
    fn no_active_skills_is_an_error() {
        let fx = Fx::new(vec![]);
        assert_eq!(next_step(&fx.input()), Err(NoActiveSkills));
    }

    #[test]
    fn standard_mode_is_unguided() {
        let mut fx = Fx::new(vec![branch("a", 0, NotStarted, &[0])]);
        fx.mode = TopicMode::Standard;
        fx.reviews_due = 2;
        assert_eq!(
            kr(&fx.step()),
            (NextStepKind::Unguided, NextStepReason::StandardMode)
        );
    }

    fn act(kind: NextStepKind, branch: Option<&str>, via: Option<CheckVia>) -> RequestedAction {
        RequestedAction {
            kind,
            branch_key: branch.map(key),
            via,
        }
    }

    #[test]
    fn socratic_refuses_off_path_actions() {
        let fx = Fx::new(vec![
            branch("a", 0, NotStarted, &[0]),
            branch("b", 1, NotStarted, &[0]),
        ]);
        let s = fx.step();
        let ok = act(NextStepKind::Diagnostic, Some("a"), Some(CheckVia::Chat));
        assert_eq!(check_action(TopicMode::Socratic, &s, &ok), Ok(()));
        for bad in [
            act(NextStepKind::Diagnostic, Some("b"), None),
            act(NextStepKind::Lesson, Some("a"), None),
            act(NextStepKind::FinalAssessment, None, None),
        ] {
            assert_eq!(
                check_action(TopicMode::Socratic, &s, &bad),
                Err(ActionRefusal::NotNextStep)
            );
        }
    }

    #[test]
    fn socratic_refuses_a_mode_the_step_does_not_offer() {
        let fx = Fx::new(vec![branch("a", 0, Learning, &[1])]);
        let s = fx.step();
        let chat = act(NextStepKind::Lesson, Some("a"), Some(CheckVia::Chat));
        assert_eq!(
            check_action(TopicMode::Socratic, &s, &chat),
            Err(ActionRefusal::ViaNotOffered)
        );
    }

    #[test]
    fn standard_mode_refuses_nothing() {
        let fx = Fx::new(vec![branch("a", 0, NotStarted, &[0])]);
        let s = fx.step();
        let any = act(NextStepKind::FinalAssessment, None, Some(CheckVia::Chat));
        assert_eq!(check_action(TopicMode::Standard, &s, &any), Ok(()));
    }

    fn with_recheck(mut b: SkillBranch, i: usize, at: OffsetDateTime) -> SkillBranch {
        b.skills[i].recheck_due_at = Some(at);
        b
    }

    #[test]
    fn rule2_reviews_due_beat_every_later_rule() {
        let mut fx = Fx::new(vec![with_recheck(
            branch("a", 0, NotStarted, &[0]),
            0,
            NOW - Duration::hours(1),
        )]);
        fx.reviews_due = 3;
        fx.lesson_generation = Some(job(2));
        fx.completion = TopicCompletion::Completed;
        let s = fx.step();
        assert_eq!(kr(&s), (NextStepKind::Reviews, NextStepReason::ReviewsDue));
        assert_eq!(s.due_count, Some(3));
        assert_eq!(s.via, &[]);
    }

    #[test]
    fn rule3_recheck_carries_skill_branch_and_chat_only() {
        let mut fx = Fx::new(vec![
            branch("a", 0, Passed, &[4]),
            with_recheck(
                branch("b", 1, Learning, &[1, 2]),
                1,
                NOW - Duration::hours(1),
            ),
        ]);
        fx.last_check_via = Some(CheckVia::Chat);
        fx.lesson_generation = Some(job(2));
        fx.completion = TopicCompletion::Completed;
        let s = fx.step();
        assert_eq!(kr(&s), (NextStepKind::Recheck, NextStepReason::RecheckDue));
        assert_eq!(s.skill_key, Some(key("b_s1")));
        assert_eq!(s.branch_key, Some(key("b")));
        assert_eq!(s.via, &[CheckVia::Chat]);
        assert_eq!(s.default_via, Some(CheckVia::Chat));
    }

    #[test]
    fn rule3_default_via_lesson_is_not_offered_for_recheck() {
        let mut fx = Fx::new(vec![with_recheck(
            branch("a", 0, Learning, &[1]),
            0,
            NOW - Duration::hours(1),
        )]);
        fx.last_check_via = Some(CheckVia::Lesson);
        assert_eq!(fx.step().default_via, None);
    }

    #[test]
    fn rule3_future_recheck_is_ignored() {
        let fx = Fx::new(vec![with_recheck(
            branch("a", 0, Learning, &[1]),
            0,
            NOW + Duration::hours(1),
        )]);
        assert_eq!(fx.step().kind, NextStepKind::Lesson);
    }

    #[test]
    fn rule3_oldest_due_wins() {
        let mut b = branch("a", 0, Learning, &[1, 1]);
        b.skills[0].recheck_due_at = Some(NOW - Duration::hours(1));
        b.skills[1].recheck_due_at = Some(NOW - Duration::hours(5));
        assert_eq!(Fx::new(vec![b]).step().skill_key, Some(key("a_s1")));
    }

    #[test]
    fn rule4_lesson_generation_waits_and_beats_later_rules() {
        let mut fx = Fx::new(vec![branch("a", 0, Learning, &[1])]);
        fx.lesson_generation = Some(job(9));
        fx.completion = TopicCompletion::Completed;
        let s = fx.step();
        assert_eq!(
            kr(&s),
            (NextStepKind::Wait, NextStepReason::LessonGenerating)
        );
        assert_eq!(s.job_id, Some(job(9)));
        assert_eq!(s.via, &[]);
    }

    #[test]
    fn rule5_completed() {
        let mut fx = Fx::new(vec![branch("a", 0, Passed, &[4])]);
        fx.completion = TopicCompletion::Completed;
        let s = fx.step();
        assert_eq!(kr(&s), (NextStepKind::Completed, NextStepReason::AllDone));
        assert_eq!(s.via, &[]);
    }

    #[test]
    fn rule6_branch_cooldown_elapsed_offers_the_assessment() {
        let mut fx = Fx::new(vec![branch("a", 0, AssessmentReady, &[4])]);
        fx.failed.push(FailedAssessment {
            scope: AssessmentScope::Branch(key("a")),
            ended_at: NOW - Duration::hours(25),
        });
        assert_eq!(fx.step().kind, NextStepKind::BranchAssessment);
    }

    #[test]
    fn open_lesson_is_filled_for_diagnostic_and_branch_assessment() {
        let open = |b: &str, kind| OpenLesson {
            branch_key: Some(key(b)),
            kind,
            lesson_id: lesson(5),
            created_at: NOW,
        };
        let mut fx = Fx::new(vec![branch("a", 0, NotStarted, &[0])]);
        fx.open.push(open("a", OpenLessonKind::Diagnostic));
        fx.open.push(open("zzz", OpenLessonKind::Diagnostic));
        let s = fx.step();
        assert_eq!(
            (s.kind, s.lesson_id),
            (NextStepKind::Diagnostic, Some(lesson(5)))
        );

        let mut fx = Fx::new(vec![branch("a", 0, AssessmentReady, &[4])]);
        fx.open.push(open("a", OpenLessonKind::BranchAssessment));
        let s = fx.step();
        assert_eq!(
            (s.kind, s.lesson_id),
            (NextStepKind::BranchAssessment, Some(lesson(5)))
        );

        // A lesson open for another branch is not offered.
        let mut fx = Fx::new(vec![branch("a", 0, AssessmentReady, &[4])]);
        fx.open.push(open("b", OpenLessonKind::BranchAssessment));
        assert_eq!(fx.step().lesson_id, None);
    }

    fn open_of(b: Option<&str>, kind: OpenLessonKind, n: u128, at: OffsetDateTime) -> OpenLesson {
        OpenLesson {
            branch_key: b.map(key),
            kind,
            lesson_id: lesson(n),
            created_at: at,
        }
    }

    #[test]
    fn open_lesson_of_another_kind_is_never_offered() {
        use OpenLessonKind::{
            BranchAssessment as Ba, Diagnostic as Di, FinalAssessment as Fi, Learning as Le,
        };
        // Leftover learning lesson on a diagnostic step, and vice versa.
        let mut fx = Fx::new(vec![branch("a", 0, NotStarted, &[0])]);
        fx.open.push(open_of(Some("a"), Le, 1, NOW));
        assert_eq!(fx.step().lesson_id, None);
        let mut fx = Fx::new(vec![branch("a", 0, Learning, &[1])]);
        fx.open.push(open_of(Some("a"), Di, 1, NOW));
        fx.open.push(open_of(Some("a"), Ba, 2, NOW));
        assert_eq!(fx.step().lesson_id, None);
        let mut fx = Fx::new(vec![branch("a", 0, AssessmentReady, &[4])]);
        fx.open.push(open_of(Some("a"), Le, 1, NOW));
        assert_eq!(fx.step().lesson_id, None);
        let mut fx = Fx::new(vec![branch("a", 0, Passed, &[4])]);
        fx.open.push(open_of(None, Ba, 1, NOW));
        assert_eq!(fx.step().lesson_id, None);
        fx.open.push(open_of(None, Fi, 2, NOW));
        assert_eq!(fx.step().lesson_id, Some(lesson(2)));
    }

    #[test]
    fn learning_lesson_without_branch_is_offered_on_any_branch_lesson_step() {
        use OpenLessonKind::{Diagnostic as Di, Learning as Le};
        let mut fx = Fx::new(vec![
            branch("a", 0, Passed, &[4]),
            branch("b", 1, Learning, &[1]),
        ]);
        fx.open.push(open_of(None, Le, 1, NOW));
        let s = fx.step();
        assert_eq!(s.kind, NextStepKind::Lesson);
        assert_eq!(s.lesson_id, Some(lesson(1)));
        // Only learning lessons: a branchless one of another kind is not.
        let mut fx = Fx::new(vec![branch("a", 0, Learning, &[1])]);
        fx.open.push(open_of(None, Di, 2, NOW));
        assert_eq!(fx.step().lesson_id, None);
        // And not on a diagnostic step.
        let mut fx = Fx::new(vec![branch("a", 0, NotStarted, &[0])]);
        fx.open.push(open_of(None, Le, 3, NOW));
        assert_eq!(fx.step().lesson_id, None);
    }

    #[test]
    fn most_recent_open_lesson_wins() {
        let mut fx = Fx::new(vec![branch("a", 0, Learning, &[1])]);
        fx.open.push(open_of(
            Some("a"),
            OpenLessonKind::Learning,
            1,
            NOW - Duration::hours(2),
        ));
        fx.open.push(open_of(
            Some("a"),
            OpenLessonKind::Learning,
            2,
            NOW - Duration::hours(1),
        ));
        fx.open.push(open_of(
            Some("a"),
            OpenLessonKind::Learning,
            3,
            NOW - Duration::hours(3),
        ));
        assert_eq!(fx.step().lesson_id, Some(lesson(2)));
    }

    #[test]
    fn cooldown_boundary_is_available_at_exactly_24h() {
        let mut fx = Fx::new(vec![branch("a", 0, AssessmentReady, &[4])]);
        fx.failed.push(FailedAssessment {
            scope: AssessmentScope::Branch(key("a")),
            ended_at: NOW - ASSESSMENT_COOLDOWN,
        });
        assert_eq!(fx.step().kind, NextStepKind::BranchAssessment);
        fx.failed[0].ended_at = NOW - ASSESSMENT_COOLDOWN + Duration::seconds(1);
        assert_eq!(fx.step().kind, NextStepKind::Wait);
    }

    #[test]
    fn latest_failure_wins() {
        let scope = AssessmentScope::Branch(key("a"));
        let mut fx = Fx::new(vec![branch("a", 0, AssessmentReady, &[4])]);
        let old = NOW - Duration::hours(30);
        let recent = NOW - Duration::hours(1);
        // Either input order: the recent failure sets the wait.
        for order in [[old, recent], [recent, old]] {
            fx.failed = order
                .iter()
                .map(|e| FailedAssessment {
                    scope: scope.clone(),
                    ended_at: *e,
                })
                .collect();
            let s = fx.step();
            assert_eq!(s.kind, NextStepKind::Wait);
            assert_eq!(s.available_at, Some(recent + ASSESSMENT_COOLDOWN));
        }
    }

    #[test]
    fn failures_are_isolated_by_scope() {
        let recent = NOW - Duration::hours(1);
        // A failure on branch a does not block branch b...
        let mut fx = Fx::new(vec![
            branch("a", 0, Learning, &[1]),
            branch("b", 1, AssessmentReady, &[4]),
        ]);
        fx.failed.push(FailedAssessment {
            scope: AssessmentScope::Branch(key("a")),
            ended_at: recent,
        });
        fx.branches[0] = branch("a", 0, Passed, &[4]);
        assert_eq!(fx.step().kind, NextStepKind::BranchAssessment);
        // ...nor the final assessment.
        let mut fx = Fx::new(vec![branch("a", 0, Passed, &[4])]);
        fx.failed.push(FailedAssessment {
            scope: AssessmentScope::Branch(key("a")),
            ended_at: recent,
        });
        assert_eq!(fx.step().kind, NextStepKind::FinalAssessment);
        // A failed final does not block a branch assessment.
        let mut fx = Fx::new(vec![branch("a", 0, AssessmentReady, &[4])]);
        fx.failed.push(FailedAssessment {
            scope: AssessmentScope::Final,
            ended_at: recent,
        });
        assert_eq!(fx.step().kind, NextStepKind::BranchAssessment);
    }

    #[test]
    fn failed_branch_assessment_with_a_demoted_skill_goes_back_to_lessons() {
        let mut fx = Fx::new(vec![branch("a", 0, AssessmentReady, &[4, 3])]);
        fx.failed.push(FailedAssessment {
            scope: AssessmentScope::Branch(key("a")),
            ended_at: NOW - Duration::hours(1),
        });
        assert_eq!(fx.step().kind, NextStepKind::Lesson);
    }

    #[test]
    fn diagnostic_with_an_estimated_skill_says_estimates_to_confirm() {
        // Started branch, one skill estimated: the diagnostic confirms it.
        let mut b = branch("a", 0, Learning, &[3, 2]);
        b.skills[1].estimated = true;
        let s = Fx::new(vec![b]).step();
        assert_eq!(
            kr(&s),
            (NextStepKind::Diagnostic, NextStepReason::EstimatesToConfirm)
        );
        assert_eq!(s.reason.as_str(), "estimates_to_confirm");
        assert_eq!(s.via, BOTH);

        // Not started and nothing estimated: still branch_start.
        let s = Fx::new(vec![branch("a", 0, NotStarted, &[0])]).step();
        assert_eq!(s.reason, NextStepReason::BranchStart);

        // A retired estimated skill does not count.
        let mut b = branch("a", 0, NotStarted, &[0, 0]);
        b.skills[1].estimated = true;
        b.skills[1].status = SkillStatus::Retired;
        assert_eq!(Fx::new(vec![b]).step().reason, NextStepReason::BranchStart);
    }

    #[test]
    fn passed_branch_with_an_estimated_skill_gets_a_lesson_not_a_diagnostic() {
        let mut b = branch("a", 0, Passed, &[3, 4]);
        b.skills[0].estimated = true;
        let s = Fx::new(vec![b]).step();
        assert_eq!(
            kr(&s),
            (NextStepKind::Lesson, NextStepReason::SkillsBelowTarget)
        );
    }

    #[test]
    fn rule1_generating_or_none_beats_due_reviews() {
        for state in [SkillsState::Generating, SkillsState::None] {
            let mut fx = Fx::new(vec![branch("a", 0, Learning, &[1])]);
            fx.skills_state = state;
            fx.reviews_due = 4;
            assert_eq!(fx.step().reason, NextStepReason::SkillsGenerating);
        }
    }

    #[test]
    fn rule3_same_date_ties_break_by_branch_then_skill_position() {
        let at = NOW - Duration::hours(1);
        let mut a = branch("a", 0, Learning, &[1, 1]);
        let mut b = branch("b", 1, Learning, &[1, 1]);
        a.skills[1].recheck_due_at = Some(at);
        b.skills[0].recheck_due_at = Some(at);
        // Branch order wins over skill position, whatever the input order.
        for branches in [vec![a.clone(), b.clone()], vec![b.clone(), a.clone()]] {
            assert_eq!(Fx::new(branches).step().skill_key, Some(key("a_s1")));
        }
        a.skills[0].recheck_due_at = Some(at);
        assert_eq!(Fx::new(vec![b, a]).step().skill_key, Some(key("a_s0")));
    }

    #[test]
    fn branches_are_walked_by_position_not_input_order() {
        let fx = Fx::new(vec![
            branch("b", 1, NotStarted, &[0]),
            branch("a", 0, NotStarted, &[0]),
        ]);
        assert_eq!(fx.step().branch_key, Some(key("a")));
    }

    #[test]
    fn check_action_edge_cases() {
        let fx = Fx::new(vec![branch("a", 0, Learning, &[1])]);
        let s = fx.step();
        let no_via = act(NextStepKind::Lesson, Some("a"), None);
        assert_eq!(check_action(TopicMode::Socratic, &s, &no_via), Ok(()));

        // A branch key on a step that has none.
        let fx = Fx::new(vec![branch("a", 0, Passed, &[4])]);
        let s = fx.step();
        assert_eq!(s.kind, NextStepKind::FinalAssessment);
        let wrong = act(NextStepKind::FinalAssessment, Some("a"), None);
        assert_eq!(
            check_action(TopicMode::Socratic, &s, &wrong),
            Err(ActionRefusal::NotNextStep)
        );

        // A non-startable step: matching it is accepted by the domain, the API
        // answers 422 before asking; a different kind is refused.
        let mut fx = Fx::new(vec![branch("a", 0, Learning, &[1])]);
        fx.lesson_generation = Some(job(3));
        let s = fx.step();
        assert_eq!(s.kind, NextStepKind::Wait);
        let wait = act(NextStepKind::Wait, None, None);
        assert_eq!(check_action(TopicMode::Socratic, &s, &wait), Ok(()));
        let lesson_req = act(NextStepKind::Lesson, Some("a"), None);
        assert_eq!(
            check_action(TopicMode::Socratic, &s, &lesson_req),
            Err(ActionRefusal::NotNextStep)
        );
    }

    #[test]
    fn rule7_final_assessment_carries_its_open_lesson() {
        let mut fx = Fx::new(vec![branch("a", 0, Passed, &[4])]);
        fx.open.push(OpenLesson {
            branch_key: Some(key("a")),
            kind: OpenLessonKind::Learning,
            lesson_id: lesson(1),
            created_at: NOW,
        });
        fx.open.push(OpenLesson {
            branch_key: None,
            kind: OpenLessonKind::FinalAssessment,
            lesson_id: lesson(2),
            created_at: NOW,
        });
        fx.last_check_via = Some(CheckVia::Lesson);
        let s = fx.step();
        assert_eq!(s.kind, NextStepKind::FinalAssessment);
        assert_eq!(s.lesson_id, Some(lesson(2)));
        assert_eq!(s.default_via, Some(CheckVia::Lesson));
    }

    #[test]
    fn branch_without_active_skills_is_skipped() {
        let mut empty = branch("a", 0, NotStarted, &[0]);
        empty.skills[0].status = SkillStatus::Retired;
        let fx = Fx::new(vec![empty, branch("b", 1, Learning, &[1])]);
        assert_eq!(fx.step().branch_key, Some(key("b")));
    }

    #[test]
    fn retired_skills_are_ignored() {
        // The retired skill is below target and due for a recheck: neither counts.
        let mut b = branch("a", 0, AssessmentReady, &[4, 0]);
        b.skills[1].status = SkillStatus::Retired;
        b.skills[1].recheck_due_at = Some(NOW - Duration::hours(1));
        assert_eq!(Fx::new(vec![b]).step().kind, NextStepKind::BranchAssessment);
    }

    #[test]
    fn target_five_keeps_level_four_skills_below_target() {
        let mut fx = Fx::new(vec![branch("a", 0, Learning, &[4])]);
        assert_eq!(fx.step().kind, NextStepKind::BranchAssessment);
        fx.target = TargetLevel::Five;
        assert_eq!(fx.step().kind, NextStepKind::Lesson);
    }

    #[test]
    fn kind_names_round_trip_and_only_actions_are_startable() {
        for k in [
            NextStepKind::ConfirmSkills,
            NextStepKind::Reviews,
            NextStepKind::Recheck,
            NextStepKind::Diagnostic,
            NextStepKind::Lesson,
            NextStepKind::BranchAssessment,
            NextStepKind::FinalAssessment,
            NextStepKind::Wait,
            NextStepKind::Completed,
            NextStepKind::Unguided,
        ] {
            assert_eq!(NextStepKind::parse(k.as_str()), Some(k));
        }
        assert_eq!(NextStepKind::parse("nope"), None);
        assert!(NextStepKind::Lesson.is_startable());
        assert!(NextStepKind::FinalAssessment.is_startable());
        assert!(!NextStepKind::Wait.is_startable());
        assert!(!NextStepKind::Unguided.is_startable());
    }

    fn avail(
        mode: TopicMode,
        confirmed: bool,
        branches: &[SkillBranch],
        failed: &[FinalFailure],
    ) -> FinalAvailability {
        let failed: Vec<FailedAssessment> = failed
            .iter()
            .map(|f| FailedAssessment {
                scope: f.0.clone(),
                ended_at: f.1,
            })
            .collect();
        final_availability(mode, confirmed, branches, TargetLevel::Four, &failed, NOW)
    }
    type FinalFailure = (AssessmentScope, OffsetDateTime);

    #[test]
    fn final_availability_socratic_needs_skills_at_target_and_every_branch_passed() {
        let s = TopicMode::Socratic;
        let passed = [
            branch("a", 0, Passed, &[4]),
            branch("b", 1, Passed, &[4, 5]),
        ];
        assert_eq!(avail(s, true, &passed, &[]), FinalAvailability::Available);
        // A skill below target.
        let low = [
            branch("a", 0, Passed, &[4]),
            branch("b", 1, Passed, &[4, 3]),
        ];
        assert_eq!(avail(s, true, &low, &[]), FinalAvailability::Locked);
        // A branch not passed, skills at target.
        let open = [
            branch("a", 0, Passed, &[4]),
            branch("b", 1, AssessmentReady, &[4]),
        ];
        assert_eq!(avail(s, true, &open, &[]), FinalAvailability::Locked);
        // The map is not confirmed.
        assert_eq!(avail(s, false, &passed, &[]), FinalAvailability::Locked);
        // No active skill at all.
        assert_eq!(avail(s, true, &[], &[]), FinalAvailability::Locked);
        // A branch with only retired skills does not hold it back.
        let mut empty = branch("c", 2, NotStarted, &[0]);
        empty.skills[0].status = SkillStatus::Retired;
        let with_empty = [branch("a", 0, Passed, &[4]), empty];
        assert_eq!(
            avail(s, true, &with_empty, &[]),
            FinalAvailability::Available
        );
    }

    #[test]
    fn final_availability_standard_needs_the_skills_alone() {
        let st = TopicMode::Standard;
        let open = [branch("a", 0, Learning, &[4, 4])];
        assert_eq!(avail(st, false, &open, &[]), FinalAvailability::Available);
        let low = [branch("a", 0, Learning, &[4, 2])];
        assert_eq!(avail(st, false, &low, &[]), FinalAvailability::Locked);
    }

    #[test]
    fn final_availability_cooldown_ends_at_exactly_24h_and_ignores_branch_failures() {
        let s = TopicMode::Socratic;
        let b = [branch("a", 0, Passed, &[4])];
        let recent = NOW - Duration::hours(1);
        assert_eq!(
            avail(s, true, &b, &[(AssessmentScope::Final, recent)]),
            FinalAvailability::Cooldown {
                available_at: recent + ASSESSMENT_COOLDOWN
            }
        );
        assert_eq!(
            avail(
                s,
                true,
                &b,
                &[(AssessmentScope::Final, NOW - ASSESSMENT_COOLDOWN)]
            ),
            FinalAvailability::Available
        );
        assert_eq!(
            avail(s, true, &b, &[(AssessmentScope::Branch(key("a")), recent)]),
            FinalAvailability::Available
        );
    }
}
