//! What the Tutor is told about its session (`chat.md` §6.4): the mode text,
//! the skill map of the branch and the question waiting for an answer.
//!
//! The sections take plain data so the eval runner (which scripts its slots
//! and map as text) and the chat service render byte-identical context.

use domain::{AssessmentKind, TutorSessionStatus};
use domain::{
    Skill, SkillBranch, SkillStatus, Slot, SlotKind, SlotStatus, TutorMode, TutorSession,
};

use crate::context::one_line;
use crate::prompts::TutorPrompts;

/// The mode the Tutor works in for a turn. A surprise session whose single
/// question is no longer open continues as `free` (`chat.md` §6.1): one value,
/// resolved once at the start of the turn, serves the label, the text, the
/// map and the tool check, so they cannot disagree.
///
/// The exception is the turn whose person's message is the answer that closed
/// the question (`answered_here`): it is a retry of the turn that graded it,
/// and `grade_answer` must still be admitted to return the stored verdict.
#[must_use]
pub fn effective_mode(
    session: &TutorSession,
    has_open_slot: bool,
    answered_here: bool,
) -> TutorMode {
    if session.mode == TutorMode::Surprise && !has_open_slot && !answered_here {
        TutorMode::Free
    } else {
        session.mode
    }
}

/// The tools a mode admits (`chat.md` §6.4).
#[must_use]
pub fn mode_allows(mode: TutorMode, tool: &str) -> bool {
    use crate::tutor_tools::{
        GRADE_ANSWER, NEXT_QUESTION, PROPOSE_MISSION_CHANGE, REQUEST_LESSON, SAVE_MISSION_DRAFT,
        SAVE_PREFERENCE,
    };
    match mode {
        TutorMode::Interview => matches!(
            tool,
            SAVE_MISSION_DRAFT | PROPOSE_MISSION_CHANGE | REQUEST_LESSON | SAVE_PREFERENCE
        ),
        TutorMode::Free => matches!(
            tool,
            REQUEST_LESSON | SAVE_PREFERENCE | PROPOSE_MISSION_CHANGE
        ),
        TutorMode::Diagnostic | TutorMode::Assessment | TutorMode::Surprise => {
            matches!(tool, NEXT_QUESTION | GRADE_ANSWER | SAVE_PREFERENCE)
        }
    }
}

/// The sections appended to the context block of a turn with a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeSections {
    pub mode: TutorMode,
    /// Lines of the branch map, free text (`- key: livello N` in production).
    pub skill_map: Option<String>,
    /// The open question, as rendered by [`render_pending_slot`].
    pub pending: Option<String>,
}

/// Appends the sections to the assembled context, after any lesson note.
/// Layout shared with `evals/src/roles/tutor_modes.rs`.
#[must_use]
pub fn append_mode_sections(
    prompts: &TutorPrompts,
    context: &str,
    sections: &ModeSections,
) -> String {
    let text = prompts.modes.text(sections.mode).trim();
    let mut out = format!(
        "{context}\n\n## Modalità della sessione\n{}\n{text}",
        sections.mode
    );
    if let Some(map) = &sections.skill_map {
        out.push_str("\n\n## Mappa delle abilità del ramo\n");
        out.push_str(map.trim());
    }
    if let Some(slot) = &sections.pending {
        out.push_str("\n\n## Domanda in attesa di risposta\n");
        out.push_str(slot);
    }
    out
}

/// One line per fact, like the other context sections. The question text is
/// shown only when it is known (the Tutor writes the questions of most slots).
#[must_use]
pub fn render_pending_slot(
    slot_id: &str,
    kind: &str,
    skill_key: Option<&str>,
    question_text: Option<&str>,
) -> String {
    let mut out = format!(
        "Slot: {slot_id}\nTipo: {kind}\nAbilità: {}",
        skill_key.unwrap_or("nessuna")
    );
    if let Some(q) = question_text {
        out.push_str("\nDomanda posta: ");
        out.push_str(&one_line(q));
    }
    out
}

/// `- key: livello N`, one line per active skill.
#[must_use]
pub fn render_skill_map<'a>(skills: impl IntoIterator<Item = &'a Skill>) -> String {
    skills
        .into_iter()
        .filter(|s| s.status == SkillStatus::Active)
        .map(|s| format!("- {}: livello {}", s.key, s.level.get()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The skills the map of a session shows (`None`: no map). A diagnostic or
/// branch assessment shows its branch; a final assessment, every branch; a
/// surprise question, the branch of the skill it checks.
fn map_skills<'a>(
    session: &TutorSession,
    open_slot: Option<&Slot>,
    branches: &'a [SkillBranch],
) -> Vec<&'a Skill> {
    let in_branch = |key: &domain::SkillKey| {
        branches
            .iter()
            .filter(|b| &b.key == key)
            .flat_map(|b| b.skills.iter())
            .collect::<Vec<_>>()
    };
    match session.mode {
        TutorMode::Interview | TutorMode::Free => Vec::new(),
        TutorMode::Diagnostic => session.branch_key.as_ref().map_or_else(Vec::new, in_branch),
        TutorMode::Assessment => match (session.assessment_kind, &session.branch_key) {
            (Some(AssessmentKind::Final), _) => branches.iter().flat_map(|b| &b.skills).collect(),
            (_, Some(key)) => in_branch(key),
            _ => Vec::new(),
        },
        TutorMode::Surprise => open_slot
            .and_then(|s| s.plan.skill_key.as_ref())
            .and_then(|skill| {
                branches
                    .iter()
                    .find(|b| b.skills.iter().any(|s| &s.key == skill))
            })
            .map_or_else(Vec::new, |b| b.skills.iter().collect()),
    }
}

/// What the chat service reads about the session at the start of a turn.
#[derive(Debug, Clone)]
pub struct SessionTurn {
    pub session: TutorSession,
    /// See [`effective_mode`].
    pub mode: TutorMode,
    pub open_slot: Option<Slot>,
    /// The slot this turn's message already answered (graded, or left
    /// pending): set on the retry of a turn that graded it.
    pub answered_slot: Option<Slot>,
    /// Rendered map of the branch; `None` when the mode has none.
    pub skill_map: Option<String>,
}

impl SessionTurn {
    /// `None` when the session is not open (closed since the message started),
    /// unless it is the finished recheck session of the answer being replayed.
    #[must_use]
    pub fn new(
        session: TutorSession,
        open_slot: Option<Slot>,
        answered_slot: Option<Slot>,
        branches: &[SkillBranch],
    ) -> Option<Self> {
        let replay = answered_slot.is_some()
            && session.mode == TutorMode::Surprise
            && session.for_recheck
            && session.status == TutorSessionStatus::Finished;
        if !(session.is_open() || replay) || session.status == TutorSessionStatus::Preparing {
            return None;
        }
        let mode = effective_mode(&session, open_slot.is_some(), answered_slot.is_some());
        let skill_map = if mode.is_exam() {
            let shown = open_slot.as_ref().or(answered_slot.as_ref());
            let map = render_skill_map(map_skills(&session, shown, branches));
            (!map.is_empty()).then_some(map)
        } else {
            None
        };
        Some(Self {
            session,
            mode,
            open_slot,
            answered_slot,
            skill_map,
        })
    }

    /// The sections of the turn. `question_asked`: the person has already
    /// been given the open question. A surprise slot exists from the start of
    /// the session, before anyone asks it, and `surprise.md` reads the pending
    /// section as "the last message is the answer".
    #[must_use]
    pub fn sections(&self, question_asked: bool) -> ModeSections {
        let open = self
            .open_slot
            .as_ref()
            .filter(|s| s.status == SlotStatus::Open)
            .filter(|s| question_asked || s.plan.kind != SlotKind::Surprise);
        // The answered slot is shown as the question of the turn, with its id:
        // the model needs it to call `grade_answer` again.
        let pending = open.or(self.answered_slot.as_ref()).map(|s| {
            render_pending_slot(
                &s.id.to_string(),
                s.plan.kind.as_str(),
                s.plan.skill_key.as_ref().map(domain::SkillKey::as_str),
                s.question_text.as_deref(),
            )
        });
        ModeSections {
            mode: self.mode,
            skill_map: self.skill_map.clone(),
            pending,
        }
    }
}
