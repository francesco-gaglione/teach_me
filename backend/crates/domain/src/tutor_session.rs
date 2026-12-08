//! Tutor sessions and their slots (`docs/contracts/chat.md` §6).
//!
//! A session is one run of the Tutor in a topic with a fixed mode. A slot is
//! one question of an exam session (diagnostic, assessment, surprise). Slots
//! are internal: they never reach the API.

use std::fmt;
use std::str::FromStr;

use time::{Duration, OffsetDateTime};

use crate::evidence::Probe;
use crate::ids::{JobId, MessageId, SlotId, TopicId, TutorSessionId};
use crate::skill::{SkillKey, SkillLevel};

/// Without a message for this long an open session is abandoned (§6.1).
pub const SESSION_IDLE_LIMIT: Duration = Duration::hours(24);
/// Bounds of `rubric_points` of an integrated slot (§6.2).
pub const RUBRIC_POINTS_MIN: usize = 2;
pub const RUBRIC_POINTS_MAX: usize = 6;
pub const RUBRIC_POINT_MAX_CHARS: usize = 200;
/// Bound of the `rubric` text of the other kinds (`sdui.md` §4).
pub const RUBRIC_MAX_CHARS: usize = 1500;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown tutor session value `{0}`")]
pub struct UnknownTutorValue(pub String);

/// String enum whose wire form is part of the contract.
macro_rules! wire_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }
        }

        impl FromStr for $name {
            type Err = UnknownTutorValue;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s {
                    $($text => Ok(Self::$variant),)+
                    other => Err(UnknownTutorValue(other.to_owned())),
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

wire_enum!(TutorMode {
    Interview => "interview",
    Free => "free",
    Diagnostic => "diagnostic",
    Assessment => "assessment",
    Surprise => "surprise",
});

impl TutorMode {
    /// Modes that ask graded questions through slots.
    #[must_use]
    pub const fn is_exam(self) -> bool {
        matches!(self, Self::Diagnostic | Self::Assessment | Self::Surprise)
    }
}

wire_enum!(AssessmentKind {
    Branch => "branch",
    Final => "final",
});

wire_enum!(OpenedFrom {
    Topic => "topic",
    AskAgent => "ask_agent",
    TalkToTutor => "talk_to_tutor",
    NextStep => "next_step",
});

wire_enum!(TutorSessionStatus {
    Preparing => "preparing",
    Active => "active",
    Finished => "finished",
    Abandoned => "abandoned",
});

impl TutorSessionStatus {
    /// `preparing` and `active`: at most one such session per topic.
    #[must_use]
    pub const fn is_open(self) -> bool {
        matches!(self, Self::Preparing | Self::Active)
    }
}

/// A level the session moved a skill to (`result.level_changes`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LevelChange {
    pub skill_key: SkillKey,
    pub from: SkillLevel,
    pub to: SkillLevel,
}

/// Outcome of a finished session (§6.1). `passed` stays `None` while
/// `pending_count > 0` (§6.5) and for sessions that are not assessments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionResult {
    pub passed: Option<bool>,
    pub level_changes: Vec<LevelChange>,
    pub pending_count: u32,
}

/// The integrated problem of a final assessment and the points its answer is
/// graded against (`chat.md` §6.2), already checked by the preparer. Kept
/// apart from the session (the points are backend-only) until the `integrated`
/// slot's turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegratedProblem {
    pub text: String,
    pub points: Vec<String>,
}

/// A rule of the session or slot lifecycle was violated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TutorRuleError {
    #[error("only an assessment session has an assessment kind")]
    AssessmentKindMismatch,
    #[error("a branch assessment needs a branch key; only a diagnostic also has one")]
    BranchKeyMismatch,
    #[error("only an assessment session has a plan")]
    PlanNotAssessment,
    #[error("only a surprise session can be started for a recheck")]
    RecheckNotSurprise,
    #[error("only an assessment session can be preparing")]
    PreparingNotAssessment,
    #[error("the session is not open")]
    NotOpen,
    #[error("the session is not preparing")]
    NotPreparing,
    #[error("the skill key must be absent exactly for the integrated kind")]
    SkillKeyMismatch,
    #[error("difficulty is for the diagnostic kind only, and required there")]
    DifficultyMismatch,
    #[error("prepared_text is for the integrated kind only, and required there")]
    PreparedTextMismatch,
    #[error("rubric_points are for the integrated kind only (2-6, 1-200 characters each)")]
    RubricPointsMismatch,
    #[error("rubric is required for kinds other than integrated (1-1500 characters)")]
    RubricMismatch,
    #[error("the slot is not open")]
    SlotNotOpen,
    #[error("the slot is not pending")]
    SlotNotPending,
    #[error("a slot is graded exactly when it has a verdict and a grading time")]
    SlotGradingMismatch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TutorSession {
    pub id: TutorSessionId,
    pub topic_id: TopicId,
    pub mode: TutorMode,
    pub assessment_kind: Option<AssessmentKind>,
    pub branch_key: Option<SkillKey>,
    pub opened_from: OpenedFrom,
    pub status: TutorSessionStatus,
    pub result: Option<SessionResult>,
    /// Internal: a surprise session started for a `recheck` next step, so it is
    /// resumed like an exam session (§6.1).
    pub for_recheck: bool,
    /// Internal: the skills an assessment asks about, in order, fixed when the
    /// session starts (`chat.md` §6.2). A final assessment's `integrated` slot
    /// is not listed: it always comes last. Empty for other modes.
    pub plan: Vec<SkillKey>,
    /// The `assessment_preparation` job of a final assessment, set when the
    /// session is created and kept for its whole life (`chat.md` §6.1).
    pub preparation_job_id: Option<JobId>,
    pub created_at: OffsetDateTime,
    pub finished_at: Option<OffsetDateTime>,
    /// Internal: time of the last message, or of the creation. Drives the
    /// abandonment after [`SESSION_IDLE_LIMIT`].
    pub last_message_at: OffsetDateTime,
}

impl TutorSession {
    /// An `active` session of a mode other than `assessment` (see
    /// [`Self::assessment`]).
    pub fn new(
        id: TutorSessionId,
        topic_id: TopicId,
        mode: TutorMode,
        opened_from: OpenedFrom,
        now: OffsetDateTime,
    ) -> Result<Self, TutorRuleError> {
        if mode == TutorMode::Assessment {
            return Err(TutorRuleError::AssessmentKindMismatch);
        }
        Ok(Self::build(
            id,
            topic_id,
            mode,
            None,
            None,
            opened_from,
            TutorSessionStatus::Active,
            now,
        ))
    }

    /// A `diagnostic` session for one branch of the skill map (`skills.md` §9).
    #[must_use]
    pub fn diagnostic(
        id: TutorSessionId,
        topic_id: TopicId,
        branch_key: SkillKey,
        opened_from: OpenedFrom,
        now: OffsetDateTime,
    ) -> Self {
        Self::build(
            id,
            topic_id,
            TutorMode::Diagnostic,
            None,
            Some(branch_key),
            opened_from,
            TutorSessionStatus::Active,
            now,
        )
    }

    /// An assessment session; `preparing` while its job runs (§6.1).
    pub fn assessment(
        id: TutorSessionId,
        topic_id: TopicId,
        kind: AssessmentKind,
        branch_key: Option<SkillKey>,
        opened_from: OpenedFrom,
        preparing: bool,
        now: OffsetDateTime,
    ) -> Result<Self, TutorRuleError> {
        if (kind == AssessmentKind::Branch) != branch_key.is_some() {
            return Err(TutorRuleError::BranchKeyMismatch);
        }
        let status = if preparing {
            TutorSessionStatus::Preparing
        } else {
            TutorSessionStatus::Active
        };
        Ok(Self::build(
            id,
            topic_id,
            TutorMode::Assessment,
            Some(kind),
            branch_key,
            opened_from,
            status,
            now,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn build(
        id: TutorSessionId,
        topic_id: TopicId,
        mode: TutorMode,
        assessment_kind: Option<AssessmentKind>,
        branch_key: Option<SkillKey>,
        opened_from: OpenedFrom,
        status: TutorSessionStatus,
        now: OffsetDateTime,
    ) -> Self {
        Self {
            id,
            topic_id,
            mode,
            assessment_kind,
            branch_key,
            opened_from,
            status,
            result: None,
            for_recheck: false,
            plan: Vec::new(),
            preparation_job_id: None,
            created_at: now,
            finished_at: None,
            last_message_at: now,
        }
    }

    /// Fixes the skills an assessment session asks about.
    pub fn with_plan(mut self, plan: Vec<SkillKey>) -> Result<Self, TutorRuleError> {
        if self.mode != TutorMode::Assessment {
            return Err(TutorRuleError::PlanNotAssessment);
        }
        self.plan = plan;
        Ok(self)
    }

    /// Records the job that prepares a `preparing` session.
    pub fn with_preparation_job(mut self, job: JobId) -> Result<Self, TutorRuleError> {
        if self.status != TutorSessionStatus::Preparing {
            return Err(TutorRuleError::PreparingNotAssessment);
        }
        self.preparation_job_id = Some(job);
        Ok(self)
    }

    /// Slots an assessment session creates in all, one per call of
    /// `next_question`: the plan, plus the integrated problem of a final one.
    #[must_use]
    pub fn planned_slots(&self) -> usize {
        self.plan.len() + usize::from(self.assessment_kind == Some(AssessmentKind::Final))
    }

    /// Marks a surprise session as started for a `recheck` next step.
    pub fn for_recheck(mut self) -> Result<Self, TutorRuleError> {
        if self.mode != TutorMode::Surprise {
            return Err(TutorRuleError::RecheckNotSurprise);
        }
        self.for_recheck = true;
        Ok(self)
    }

    /// Checks the invariants of a session read back from storage.
    pub fn validate(&self) -> Result<(), TutorRuleError> {
        if (self.mode == TutorMode::Assessment) != self.assessment_kind.is_some() {
            return Err(TutorRuleError::AssessmentKindMismatch);
        }
        // A diagnostic session also carries the branch it places.
        let branch_allowed = self.mode == TutorMode::Diagnostic
            || self.assessment_kind == Some(AssessmentKind::Branch);
        if (self.assessment_kind == Some(AssessmentKind::Branch) && self.branch_key.is_none())
            || (self.branch_key.is_some() && !branch_allowed)
        {
            return Err(TutorRuleError::BranchKeyMismatch);
        }
        if self.for_recheck && self.mode != TutorMode::Surprise {
            return Err(TutorRuleError::RecheckNotSurprise);
        }
        if !self.plan.is_empty() && self.mode != TutorMode::Assessment {
            return Err(TutorRuleError::PlanNotAssessment);
        }
        if self.status == TutorSessionStatus::Preparing && self.mode != TutorMode::Assessment {
            return Err(TutorRuleError::PreparingNotAssessment);
        }
        Ok(())
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.status.is_open()
    }

    /// The preparation job succeeded: `preparing` becomes `active`.
    /// Activation also touches `last_message_at`.
    pub fn activate(&mut self, now: OffsetDateTime) -> Result<(), TutorRuleError> {
        if self.status != TutorSessionStatus::Preparing {
            return Err(TutorRuleError::NotPreparing);
        }
        self.status = TutorSessionStatus::Active;
        self.last_message_at = now;
        Ok(())
    }

    pub fn finish(
        &mut self,
        result: SessionResult,
        now: OffsetDateTime,
    ) -> Result<(), TutorRuleError> {
        self.close(TutorSessionStatus::Finished, Some(result), now)
    }

    pub fn abandon(
        &mut self,
        result: Option<SessionResult>,
        now: OffsetDateTime,
    ) -> Result<(), TutorRuleError> {
        self.close(TutorSessionStatus::Abandoned, result, now)
    }

    fn close(
        &mut self,
        status: TutorSessionStatus,
        result: Option<SessionResult>,
        now: OffsetDateTime,
    ) -> Result<(), TutorRuleError> {
        if !self.is_open() {
            return Err(TutorRuleError::NotOpen);
        }
        self.status = status;
        self.result = result;
        self.finished_at = Some(now);
        Ok(())
    }

    /// True when the session is open and has had no message for longer than
    /// [`SESSION_IDLE_LIMIT`] at `now`.
    #[must_use]
    pub fn is_idle(&self, now: OffsetDateTime) -> bool {
        self.is_open() && now - self.last_message_at > SESSION_IDLE_LIMIT
    }
}

wire_enum!(SlotKind {
    Diagnostic => "diagnostic",
    Branch => "branch",
    FinalSkill => "final_skill",
    Integrated => "integrated",
    Surprise => "surprise",
});

wire_enum!(SlotStatus {
    Open => "open",
    Pending => "pending",
    Graded => "graded",
    Void => "void",
});

wire_enum!(
    /// Difficulty of a diagnostic question (`sdui.md` §11.2).
    Difficulty {
        Easy => "easy",
        Medium => "medium",
        Hard => "hard",
    }
);

wire_enum!(
    /// Verdict of a graded slot. `pending` is a slot status, not a verdict.
    SlotVerdict {
        Correct => "correct",
        Partial => "partial",
        Incorrect => "incorrect",
    }
);

/// What the backend decides for a slot when it creates it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotPlan {
    pub kind: SlotKind,
    /// `None` exactly for `integrated`.
    pub skill_key: Option<SkillKey>,
    /// Only for `diagnostic`, and required there.
    pub difficulty: Option<Difficulty>,
    pub probe: Probe,
    /// Only for `integrated`: the problem text, shown verbatim.
    pub prepared_text: Option<String>,
    /// Every kind but `integrated`: 1-1500 characters.
    pub rubric: Option<String>,
    /// Only for `integrated`: 2-6 strings of 1-200 characters.
    pub rubric_points: Vec<String>,
}

impl SlotPlan {
    pub fn validate(&self) -> Result<(), TutorRuleError> {
        let integrated = self.kind == SlotKind::Integrated;
        if self.skill_key.is_none() != integrated {
            return Err(TutorRuleError::SkillKeyMismatch);
        }
        if (self.kind == SlotKind::Diagnostic) != self.difficulty.is_some() {
            return Err(TutorRuleError::DifficultyMismatch);
        }
        let has_text = self
            .prepared_text
            .as_deref()
            .is_some_and(|t| !t.trim().is_empty());
        if integrated != has_text || (!integrated && self.prepared_text.is_some()) {
            return Err(TutorRuleError::PreparedTextMismatch);
        }
        let points_ok = self.rubric_points.len() >= RUBRIC_POINTS_MIN
            && self.rubric_points.len() <= RUBRIC_POINTS_MAX
            && self.rubric_points.iter().all(|p| {
                let n = p.chars().count();
                (1..=RUBRIC_POINT_MAX_CHARS).contains(&n)
            });
        if integrated != points_ok || (!integrated && !self.rubric_points.is_empty()) {
            return Err(TutorRuleError::RubricPointsMismatch);
        }
        let rubric_ok = self
            .rubric
            .as_deref()
            .is_some_and(|r| (1..=RUBRIC_MAX_CHARS).contains(&r.chars().count()));
        if (integrated && self.rubric.is_some()) || (!integrated && !rubric_ok) {
            return Err(TutorRuleError::RubricMismatch);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slot {
    pub id: SlotId,
    pub session_id: TutorSessionId,
    /// Order in the session, from 0.
    pub position: u32,
    pub plan: SlotPlan,
    /// Text of the question the Tutor asked; set when it is graded.
    pub question_text: Option<String>,
    pub status: SlotStatus,
    pub verdict: Option<SlotVerdict>,
    /// The person's message that was graded.
    pub answer_message_id: Option<MessageId>,
    /// What the Grader told the person, stored with the verdict so a retried
    /// turn gives the same words back (§6.3). `None` until the slot is graded.
    pub feedback: Option<String>,
    /// Grading attempts that left the slot `pending` (§6.5).
    pub retry_count: u32,
    pub created_at: OffsetDateTime,
    /// When the slot was first handed to the Tutor by `next_question`. A slot
    /// can exist before anyone asks it (a surprise slot is created with its
    /// session), so "the person has been asked" is read from here.
    pub asked_at: Option<OffsetDateTime>,
    pub graded_at: Option<OffsetDateTime>,
}

impl Slot {
    /// A new `open` slot.
    pub fn new(
        id: SlotId,
        session_id: TutorSessionId,
        position: u32,
        plan: SlotPlan,
        now: OffsetDateTime,
    ) -> Result<Self, TutorRuleError> {
        plan.validate()?;
        Ok(Self {
            id,
            session_id,
            position,
            plan,
            question_text: None,
            status: SlotStatus::Open,
            verdict: None,
            answer_message_id: None,
            feedback: None,
            retry_count: 0,
            created_at: now,
            asked_at: None,
            graded_at: None,
        })
    }

    /// The slot was handed to the Tutor. Only the first time counts: asking
    /// again (the call is idempotent while the slot is open) keeps the instant
    /// the question was first given.
    pub fn mark_asked(&mut self, now: OffsetDateTime) -> Result<(), TutorRuleError> {
        if self.status != SlotStatus::Open {
            return Err(TutorRuleError::SlotNotOpen);
        }
        self.asked_at.get_or_insert(now);
        Ok(())
    }

    /// The Grader answered: the slot is `graded`.
    pub fn grade(
        &mut self,
        question_text: String,
        answer: MessageId,
        verdict: SlotVerdict,
        feedback: Option<String>,
        now: OffsetDateTime,
    ) -> Result<(), TutorRuleError> {
        if !matches!(self.status, SlotStatus::Open | SlotStatus::Pending) {
            return Err(TutorRuleError::SlotNotOpen);
        }
        self.question_text = Some(question_text);
        self.answer_message_id = Some(answer);
        self.verdict = Some(verdict);
        self.feedback = feedback;
        self.status = SlotStatus::Graded;
        self.graded_at = Some(now);
        Ok(())
    }

    /// The Grader took too long: the slot waits for a retry (§6.5).
    pub fn leave_pending(
        &mut self,
        question_text: String,
        answer: MessageId,
    ) -> Result<(), TutorRuleError> {
        if self.status != SlotStatus::Open {
            return Err(TutorRuleError::SlotNotOpen);
        }
        self.question_text = Some(question_text);
        self.answer_message_id = Some(answer);
        self.status = SlotStatus::Pending;
        Ok(())
    }

    /// A retry of a pending grading did not conclude.
    pub fn count_retry(&mut self) -> Result<(), TutorRuleError> {
        if self.status != SlotStatus::Pending {
            return Err(TutorRuleError::SlotNotPending);
        }
        self.retry_count += 1;
        Ok(())
    }

    /// The session ended before the question was answered: no evidence.
    pub fn void_unanswered(&mut self) -> Result<(), TutorRuleError> {
        if self.status != SlotStatus::Open {
            return Err(TutorRuleError::SlotNotOpen);
        }
        self.status = SlotStatus::Void;
        Ok(())
    }

    /// Grading gave up: the slot yields no evidence (§6.5).
    pub fn void(&mut self) -> Result<(), TutorRuleError> {
        if self.status != SlotStatus::Pending {
            return Err(TutorRuleError::SlotNotPending);
        }
        self.status = SlotStatus::Void;
        Ok(())
    }

    /// Checks the invariants of a slot read back from storage.
    pub fn validate(&self) -> Result<(), TutorRuleError> {
        self.plan.validate()?;
        let graded = self.status == SlotStatus::Graded;
        if graded != self.verdict.is_some()
            || graded != self.graded_at.is_some()
            || (!graded && self.feedback.is_some())
        {
            return Err(TutorRuleError::SlotGradingMismatch);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;
    use uuid::Uuid;

    const T0: OffsetDateTime = datetime!(2026-12-05 10:00:00 UTC);

    fn sid() -> TutorSessionId {
        TutorSessionId::new(Uuid::from_u128(1))
    }

    fn topic() -> TopicId {
        TopicId::new(Uuid::from_u128(2))
    }

    fn key(s: &str) -> SkillKey {
        SkillKey::parse(s).unwrap()
    }

    fn plan(kind: SlotKind) -> SlotPlan {
        let integrated = kind == SlotKind::Integrated;
        SlotPlan {
            kind,
            skill_key: (!integrated).then(|| key("ownership")),
            difficulty: (kind == SlotKind::Diagnostic).then_some(Difficulty::Medium),
            probe: Probe::Standard,
            prepared_text: integrated.then(|| "Build X".to_owned()),
            rubric: (!integrated).then(|| "Explains moves".to_owned()),
            rubric_points: if integrated {
                vec!["a".into(), "b".into()]
            } else {
                Vec::new()
            },
        }
    }

    #[test]
    fn enums_round_trip_and_reject_unknown() {
        for m in ["interview", "free", "diagnostic", "assessment", "surprise"] {
            assert_eq!(m.parse::<TutorMode>().unwrap().as_str(), m);
        }
        for s in ["preparing", "active", "finished", "abandoned"] {
            assert_eq!(s.parse::<TutorSessionStatus>().unwrap().as_str(), s);
        }
        for s in ["topic", "ask_agent", "talk_to_tutor", "next_step"] {
            assert_eq!(s.parse::<OpenedFrom>().unwrap().as_str(), s);
        }
        for s in [
            "diagnostic",
            "branch",
            "final_skill",
            "integrated",
            "surprise",
        ] {
            assert_eq!(s.parse::<SlotKind>().unwrap().as_str(), s);
        }
        for s in ["open", "pending", "graded", "void"] {
            assert_eq!(s.parse::<SlotStatus>().unwrap().as_str(), s);
        }
        assert!("final".parse::<AssessmentKind>().is_ok());
        assert!("pending".parse::<SlotVerdict>().is_err());
        assert!("Active".parse::<TutorSessionStatus>().is_err());
    }

    #[test]
    fn only_assessment_has_kind_and_branch_needs_key() {
        assert!(
            TutorSession::new(
                sid(),
                topic(),
                TutorMode::Assessment,
                OpenedFrom::NextStep,
                T0
            )
            .is_err()
        );
        let s =
            TutorSession::new(sid(), topic(), TutorMode::Free, OpenedFrom::AskAgent, T0).unwrap();
        assert_eq!(s.status, TutorSessionStatus::Active);
        assert_eq!(s.last_message_at, T0);
        assert!(s.validate().is_ok());

        let branch =
            |k| TutorSession::assessment(sid(), topic(), k, None, OpenedFrom::NextStep, true, T0);
        assert_eq!(
            branch(AssessmentKind::Branch).unwrap_err(),
            TutorRuleError::BranchKeyMismatch
        );
        assert!(branch(AssessmentKind::Final).is_ok());
        let with_key = TutorSession::assessment(
            sid(),
            topic(),
            AssessmentKind::Final,
            Some(key("b")),
            OpenedFrom::NextStep,
            false,
            T0,
        );
        assert_eq!(with_key.unwrap_err(), TutorRuleError::BranchKeyMismatch);

        // A diagnostic carries its branch; a free session does not.
        let diag = TutorSession::diagnostic(sid(), topic(), key("b"), OpenedFrom::NextStep, T0);
        assert!(diag.validate().is_ok());
        let mut free =
            TutorSession::new(sid(), topic(), TutorMode::Free, OpenedFrom::Topic, T0).unwrap();
        free.branch_key = Some(key("b"));
        assert_eq!(free.validate(), Err(TutorRuleError::BranchKeyMismatch));
    }

    #[test]
    fn an_open_slot_can_be_voided_once() {
        let mut slot = Slot::new(
            SlotId::new(Uuid::from_u128(9)),
            sid(),
            0,
            plan(SlotKind::Surprise),
            T0,
        )
        .unwrap();
        slot.void_unanswered().unwrap();
        assert_eq!(slot.status, SlotStatus::Void);
        assert_eq!(slot.void_unanswered(), Err(TutorRuleError::SlotNotOpen));
    }

    #[test]
    fn recheck_only_on_surprise() {
        let free =
            TutorSession::new(sid(), topic(), TutorMode::Free, OpenedFrom::Topic, T0).unwrap();
        assert_eq!(
            free.for_recheck().unwrap_err(),
            TutorRuleError::RecheckNotSurprise
        );
        let s = TutorSession::new(
            sid(),
            topic(),
            TutorMode::Surprise,
            OpenedFrom::NextStep,
            T0,
        )
        .unwrap()
        .for_recheck()
        .unwrap();
        assert!(s.for_recheck);
    }

    #[test]
    fn lifecycle_preparing_to_finished_and_idle() {
        let mut s = TutorSession::assessment(
            sid(),
            topic(),
            AssessmentKind::Final,
            None,
            OpenedFrom::NextStep,
            true,
            T0,
        )
        .unwrap();
        assert!(s.is_open());
        s.activate(T0).unwrap();
        assert_eq!(s.activate(T0).unwrap_err(), TutorRuleError::NotPreparing);
        assert!(!s.is_idle(T0 + Duration::hours(24)));
        assert!(s.is_idle(T0 + Duration::hours(24) + Duration::seconds(1)));
        let result = SessionResult {
            passed: None,
            level_changes: vec![],
            pending_count: 1,
        };
        s.finish(result.clone(), T0).unwrap();
        assert_eq!(s.finished_at, Some(T0));
        assert!(!s.is_idle(T0 + Duration::days(9)));
        assert_eq!(s.abandon(None, T0).unwrap_err(), TutorRuleError::NotOpen);
        assert_eq!(s.result, Some(result));
    }

    #[test]
    fn slot_plan_invariants_per_kind() {
        for kind in [
            SlotKind::Diagnostic,
            SlotKind::Branch,
            SlotKind::FinalSkill,
            SlotKind::Integrated,
            SlotKind::Surprise,
        ] {
            assert!(plan(kind).validate().is_ok(), "{kind}");
        }

        let mut p = plan(SlotKind::Branch);
        p.difficulty = Some(Difficulty::Easy);
        assert_eq!(
            p.validate().unwrap_err(),
            TutorRuleError::DifficultyMismatch
        );
        let mut p = plan(SlotKind::Diagnostic);
        p.difficulty = None;
        assert_eq!(
            p.validate().unwrap_err(),
            TutorRuleError::DifficultyMismatch
        );

        let mut p = plan(SlotKind::Surprise);
        p.prepared_text = Some("x".into());
        assert_eq!(
            p.validate().unwrap_err(),
            TutorRuleError::PreparedTextMismatch
        );
        let mut p = plan(SlotKind::Integrated);
        p.prepared_text = None;
        assert_eq!(
            p.validate().unwrap_err(),
            TutorRuleError::PreparedTextMismatch
        );

        let mut p = plan(SlotKind::Integrated);
        p.rubric_points = vec!["only one".into()];
        assert_eq!(
            p.validate().unwrap_err(),
            TutorRuleError::RubricPointsMismatch
        );
        let mut p = plan(SlotKind::Integrated);
        p.rubric_points = vec!["a".repeat(201), "b".into()];
        assert_eq!(
            p.validate().unwrap_err(),
            TutorRuleError::RubricPointsMismatch
        );
        let mut p = plan(SlotKind::Branch);
        p.rubric_points = vec!["a".into(), "b".into()];
        assert_eq!(
            p.validate().unwrap_err(),
            TutorRuleError::RubricPointsMismatch
        );

        let mut p = plan(SlotKind::Integrated);
        p.rubric = Some("r".into());
        assert_eq!(p.validate().unwrap_err(), TutorRuleError::RubricMismatch);
        let mut p = plan(SlotKind::Branch);
        p.rubric = None;
        assert_eq!(p.validate().unwrap_err(), TutorRuleError::RubricMismatch);

        let mut p = plan(SlotKind::Integrated);
        p.skill_key = Some(key("x"));
        assert_eq!(p.validate().unwrap_err(), TutorRuleError::SkillKeyMismatch);
        let mut p = plan(SlotKind::Surprise);
        p.skill_key = None;
        assert_eq!(p.validate().unwrap_err(), TutorRuleError::SkillKeyMismatch);
    }

    #[test]
    fn slot_grading_lifecycle() {
        let m = MessageId::new(Uuid::from_u128(9));
        let mut s = Slot::new(
            SlotId::new(Uuid::from_u128(5)),
            sid(),
            0,
            plan(SlotKind::Surprise),
            T0,
        )
        .unwrap();
        assert_eq!(s.status, SlotStatus::Open);
        s.mark_asked(T0).unwrap();
        s.mark_asked(T0 + Duration::hours(1)).unwrap();
        assert_eq!(s.asked_at, Some(T0), "the first ask is kept");
        assert_eq!(s.count_retry().unwrap_err(), TutorRuleError::SlotNotPending);
        s.leave_pending("q?".into(), m).unwrap();
        s.count_retry().unwrap();
        assert_eq!(s.retry_count, 1);
        s.grade("q?".into(), m, SlotVerdict::Correct, Some("ok".into()), T0)
            .unwrap();
        assert!(s.validate().is_ok());
        assert_eq!(s.feedback.as_deref(), Some("ok"));
        assert_eq!(s.void().unwrap_err(), TutorRuleError::SlotNotPending);
        assert_eq!(s.graded_at, Some(T0));
    }
}
