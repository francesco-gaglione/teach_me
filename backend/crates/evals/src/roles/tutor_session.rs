//! Tutor mode cases on the production path (issue #17): a real Tutor session
//! and slot in the database, the real `SessionExamTools` behind `chat.send`, and a
//! scripted Grader. Only the Grader is replaced, and only what it says: its
//! verdicts come from the case, so a run measures the Tutor and costs nothing
//! for the grading.
//!
//! # Seeding format (shared by the cases that run here)
//!
//! - `mode`: the session's mode. `interview`, `free`, `surprise` and
//!   `diagnostic` and `assessment` run here.
//! - assessment: the skill slots (`kind` other than `integrated`) become the
//!   session's plan, in order; production makes each slot at `next_question`,
//!   and the first exists (asked) only with `pending_slot`. An `integrated`
//!   slot (last, never pending) makes it a final assessment whose problem is
//!   its `prepared_text` (optional `rubric_points`, 2-6).
//! - `skill_map`: lines `- <key>: livello <N>`. They are stored as the skills (and
//!   levels) of one branch, so the map the Tutor reads is rendered by production.
//! - `slots`: in the order the session meets them. Each has a `slot_id` that is
//!   only a LABEL (`s1`, `d1`): the runner maps the label of position N to the
//!   id production minted for the slot at position N, and shows the label in
//!   the checks, the transcript for the judge and the report.
//!   The first slot is created with the session (a surprise session has its
//!   question from the start); the others are created by production as the
//!   Tutor asks (a diagnostic), so a case lists them only for their grades.
//!   `skill` ({key, name, description}) and `probe` (`standard`, `edge_case`,
//!   `teach_back`; anything else is `standard`) describe a slot production makes
//!   itself; `question_text` is not seeded: production stores it when the slot
//!   is graded, the question the person answers is in the `history`.
//! - `pending_slot`: the label of the first slot when it has already been asked
//!   (the person is answering it). Without it the question exists but has not
//!   been asked, and the Tutor hands it out with `next_question`.
//! - `slots[].grade` ({verdict, feedback}): what the Grader answers, one entry
//!   per grading, IN ORDER. `pending` makes that grading fail with a provider
//!   error (the slot stays pending). Every later grading, whichever retry asks
//!   for it, takes the next entry: in a diagnostic the retry runs inside both
//!   exam tools; after a surprise answer left pending the session is free and
//!   the retry is the `tutor_grading` job's. An exhausted list fails the same
//!   way: the real Grader is never reached.
//! - `expect.tools.input_checks.<tool>` is checked against the labelled input
//!   of the last call to that tool.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use anyhow::{Context, anyhow, bail};
use async_trait::async_trait;
use domain::llm::{
    LlmCapabilities, LlmError, LlmEvent, LlmEventStream, LlmProvider, LlmRequest, LlmResponse,
    LlmRole, StopReason, Usage, collect_response,
};
use domain::{
    AssessmentKind, BranchStatus, IntegratedProblem, OpenedFrom, Probe, Skill, SkillBranch,
    SkillKey, SkillLevel, SkillRepository, SkillStatus, Slot, SlotId, SlotKind, SlotPlan,
    TutorMode, TutorSession, TutorSessionId, TutorSessionRepository, UserId,
};
use infrastructure::{SqliteSkillRepository, SqliteTutorSessionRepository};
use serde_json::{Value, json};
use time::{Duration, OffsetDateTime};

use crate::llm::Replay;
use crate::seed::App;
use crate::suite::Case;

/// The modes whose cases run on `chat.send` with a real session.
pub const PRODUCTION_MODES: [&str; 5] =
    ["interview", "free", "surprise", "diagnostic", "assessment"];

/// How long before the answer the question counts as asked: well clear of the
/// millisecond precision of the stored times.
const ASKED_AGO: Duration = Duration::hours(1);

/// Whether the case runs on the production path.
#[must_use]
pub fn is_production(case: &Case) -> bool {
    case.get("mode")
        .and_then(Value::as_str)
        .is_some_and(|m| PRODUCTION_MODES.contains(&m))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Say {
    Correct,
    Partial,
    Incorrect,
    /// The Grader fails: the slot stays pending.
    Pending,
}

impl Say {
    const fn word(self) -> &'static str {
        match self {
            Self::Correct => "correct",
            Self::Partial => "partial",
            Self::Incorrect => "incorrect",
            Self::Pending => "pending",
        }
    }
}

#[derive(Debug, Clone)]
struct ScriptedGrade {
    say: Say,
    feedback: Option<String>,
}

/// The Grader of a case: answers every `Grader` request from the script and
/// passes the other roles on. It never reaches the inner provider for the
/// Grader, so a run is not charged for it and needs no network for it.
pub struct ScriptedGrader {
    inner: Arc<dyn LlmProvider>,
    grades: Mutex<VecDeque<ScriptedGrade>>,
}

impl ScriptedGrader {
    fn new(inner: Arc<dyn LlmProvider>, grades: Vec<ScriptedGrade>) -> Self {
        Self {
            inner,
            grades: Mutex::new(grades.into()),
        }
    }

    /// Not retryable: the grading fails at once and the slot stays pending.
    fn next(&self) -> Result<ScriptedGrade, LlmError> {
        let next = self
            .grades
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pop_front();
        match next {
            Some(g) if g.say != Say::Pending => Ok(g),
            _ => Err(LlmError::Unsupported(String::new())),
        }
    }
}

#[async_trait]
impl LlmProvider for ScriptedGrader {
    fn capabilities(&self, role: LlmRole) -> LlmCapabilities {
        self.inner.capabilities(role)
    }

    async fn stream(&self, req: LlmRequest) -> Result<Box<dyn LlmEventStream>, LlmError> {
        if req.role != LlmRole::Grader {
            return self.inner.stream(req).await;
        }
        let grade = self.next()?;
        // The six keys of the Grader's output schema; a feedback is required
        // even where the mode hides it.
        let text = json!({
            "verdict": grade.say.word(),
            "feedback": grade.feedback.unwrap_or_else(|| "Risposta valutata.".to_owned()),
            "misconception": null,
            "follow_up": null,
            "explained": false,
            "points_met": null,
        })
        .to_string();
        Ok(Box::new(Replay(VecDeque::from([
            LlmEvent::Started {
                model: "eval-scripted-grader".into(),
                request_id: None,
            },
            LlmEvent::TextDelta { block: 0, text },
            LlmEvent::Finished {
                stop_reason: StopReason::EndTurn,
                usage: Usage::default(),
            },
        ]))))
    }

    async fn complete(&self, req: LlmRequest) -> Result<LlmResponse, LlmError> {
        if req.role != LlmRole::Grader {
            return self.inner.complete(req).await;
        }
        collect_response(self.stream(req).await?).await
    }
}

/// One skill of the case's map.
#[derive(Debug)]
struct SeedSkill {
    key: String,
    name: String,
    description: String,
    level: u8,
}

/// What a production-mode case asks the database to hold before the first step.
#[derive(Debug)]
pub struct SessionSeed {
    mode: TutorMode,
    skills: Vec<SeedSkill>,
    labels: Vec<String>,
    /// The kind, skill and probe of the first slot, when the session has one from the start.
    first: Option<(SlotKind, String, Probe)>,
    asked: bool,
    grades: Vec<ScriptedGrade>,
    /// The plan of an assessment session; `None` for the other modes.
    assessment: Option<AssessmentSeed>,
}

/// What an assessment session is made of: the skill slots production hands
/// out one per `next_question` and, for a final one, its integrated problem.
#[derive(Debug)]
struct AssessmentSeed {
    plan: Vec<String>,
    problem: Option<IntegratedProblem>,
}

/// Placeholders for a case that gives no `rubric_points`: the Tutor never
/// sees them and the Grader of a case is scripted, but production needs 2-6.
const DEFAULT_POINTS: [&str; 2] = ["Finds the problem", "Delivers a fix"];

impl AssessmentSeed {
    /// `slots` is the case's list: a branch assessment has skill slots only;
    /// a final one may have an `integrated` slot (its `prepared_text`).
    fn of(slots: &[&Value], pending: bool) -> anyhow::Result<Self> {
        let kind = |s: &Value| s["kind"].as_str().unwrap_or_default().to_owned();
        let integrated: Vec<&&Value> = slots.iter().filter(|s| kind(s) == "integrated").collect();
        if integrated.len() > 1 {
            bail!("an assessment has one `integrated` slot at most");
        }
        let final_kind = !integrated.is_empty() || slots.iter().any(|s| kind(s) == "final_skill");
        if final_kind && slots.iter().any(|s| kind(s) == "branch") {
            bail!("a `branch` slot cannot be in a final assessment");
        }
        if let Some(last) = slots.iter().position(|s| kind(s) == "integrated")
            && last + 1 != slots.len()
        {
            bail!("the `integrated` slot comes after the skill slots");
        }
        if pending && slots.first().is_some_and(|s| kind(s) == "integrated") {
            bail!("the `integrated` slot cannot be the pending one: production hands it out");
        }
        let problem = integrated
            .first()
            .map(|s| {
                let text = s["prepared_text"]
                    .as_str()
                    .context("an integrated slot needs `prepared_text`")?
                    .to_owned();
                let points = match s.get("rubric_points").and_then(Value::as_array) {
                    Some(points) => points
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect(),
                    None => DEFAULT_POINTS.map(str::to_owned).to_vec(),
                };
                anyhow::Ok(IntegratedProblem { text, points })
            })
            .transpose()?;
        if final_kind && problem.is_none() {
            bail!("a final assessment case needs an `integrated` slot: the problem of its session");
        }
        let plan = slots
            .iter()
            .filter(|s| kind(s) != "integrated")
            .map(|s| {
                s["skill"]["key"]
                    .as_str()
                    .map(str::to_owned)
                    .context("an assessment skill slot needs a `skill` with a `key`")
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        Ok(Self { plan, problem })
    }
}

fn skill_map_lines(case: &Case) -> Vec<String> {
    match case.get("skill_map") {
        Some(Value::Array(lines)) => lines
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        Some(Value::String(text)) => text.lines().map(str::to_owned).collect(),
        _ => Vec::new(),
    }
}

fn probe_of(raw: Option<&str>) -> Probe {
    match raw {
        Some("standard") | None => Probe::Standard,
        Some("edge_case") => Probe::EdgeCase,
        Some("teach_back") => Probe::TeachBack,
        Some(text) => {
            // Free text is a hint of the old format and means `standard`; a
            // word that looks like a misspelled value is probably a typo.
            let lower = text.to_lowercase();
            if !text.contains(' ') && (lower.contains("teach") || lower.contains("edge")) {
                eprintln!(
                    "warning: probe {text:?} looks like a misspelled value (standard, edge_case, teach_back): using standard"
                );
            }
            Probe::Standard
        }
    }
}

impl SessionSeed {
    /// `None` for a case that does not run here.
    pub fn of(case: &Case) -> anyhow::Result<Option<Self>> {
        if !is_production(case) {
            return Ok(None);
        }
        let mode: TutorMode = case
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .parse()
            .map_err(|e| anyhow!("{e}"))?;
        if matches!(mode, TutorMode::Interview | TutorMode::Free)
            && (case.get("slots").is_some() || case.get("pending_slot").is_some())
        {
            bail!("slots are for the modes with `next_question`: `{mode}` has none");
        }
        let slots: Vec<&Value> = case
            .get("slots")
            .and_then(Value::as_array)
            .map_or_else(Vec::new, |a| a.iter().collect());
        let mut skills: Vec<SeedSkill> = Vec::new();
        for line in skill_map_lines(case) {
            let parsed = line
                .trim()
                .strip_prefix("- ")
                .and_then(|l| l.split_once(": livello "))
                .and_then(|(key, level)| Some((key.trim(), level.trim().parse::<u8>().ok()?)));
            let Some((key, level)) = parsed else {
                bail!("`skill_map` line {line:?} is not `- <key>: livello <N>`");
            };
            skills.push(SeedSkill {
                key: key.to_owned(),
                name: key.to_owned(),
                description: String::new(),
                level,
            });
        }
        // The skills the slots check carry their name and description.
        for slot in &slots {
            let Some(skill) = slot.get("skill").filter(|s| !s.is_null()) else {
                continue;
            };
            let text = |f: &str| skill.get(f).and_then(Value::as_str).map(str::to_owned);
            let key = text("key").context("a slot skill needs a `key`")?;
            let name = text("name").unwrap_or_else(|| key.clone());
            let description = text("description").unwrap_or_default();
            match skills.iter_mut().find(|s| s.key == key) {
                Some(known) => {
                    known.name = name;
                    known.description = description;
                }
                None => skills.push(SeedSkill {
                    key,
                    name,
                    description,
                    level: 0,
                }),
            }
        }
        let has_pending = case.get("pending_slot").is_some();
        let assessment = (mode == TutorMode::Assessment)
            .then(|| AssessmentSeed::of(&slots, has_pending))
            .transpose()?;
        let first = match (mode, slots.first()) {
            (TutorMode::Surprise, Some(slot)) => {
                let key = slot["skill"]["key"]
                    .as_str()
                    .context("a surprise slot needs a `skill` with a `key`")?;
                Some((
                    SlotKind::Surprise,
                    key.to_owned(),
                    probe_of(slot["probe"].as_str()),
                ))
            }
            (TutorMode::Surprise, None) => bail!("a surprise case needs a slot"),
            // The slot the person is answering exists already; production makes
            // the others, one per `next_question`.
            (TutorMode::Assessment, Some(slot)) if has_pending => {
                let key = slot["skill"]["key"]
                    .as_str()
                    .context("an assessment slot needs a `skill` with a `key`")?;
                let kind = match assessment.as_ref() {
                    Some(a) if a.problem.is_some() => SlotKind::FinalSkill,
                    _ => SlotKind::Branch,
                };
                Some((kind, key.to_owned(), Probe::Standard))
            }
            _ => None,
        };
        let labels = slots
            .iter()
            .enumerate()
            .map(|(i, s)| match s["slot_id"].as_str().map(str::trim) {
                Some(label) if !label.is_empty() => Ok(label.to_owned()),
                _ => bail!("slot {i}: `slot_id` (its label) is missing or empty"),
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        let asked = match case.get("pending_slot").and_then(Value::as_str) {
            Some(label) => {
                if labels.first().map(String::as_str) != Some(label) {
                    bail!("`pending_slot` {label:?} must be the first slot");
                }
                true
            }
            None => false,
        };
        let grades = slots
            .iter()
            .map(|s| {
                let say = match s["grade"]["verdict"].as_str() {
                    Some("correct") => Say::Correct,
                    Some("partial") => Say::Partial,
                    Some("incorrect") => Say::Incorrect,
                    Some("pending") => Say::Pending,
                    other => bail!("slot grade verdict {other:?} is not known"),
                };
                Ok(ScriptedGrade {
                    say,
                    feedback: s["grade"]["feedback"].as_str().map(str::to_owned),
                })
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        Ok(Some(Self {
            mode,
            skills,
            labels,
            first,
            asked,
            grades,
            assessment,
        }))
    }

    /// The provider the application is built over: the Grader is the script.
    #[must_use]
    pub fn guard(&self, llm: Arc<dyn LlmProvider>) -> Arc<dyn LlmProvider> {
        Arc::new(ScriptedGrader::new(llm, self.grades.clone()))
    }

    /// Writes the skills, the session and its first slot through the
    /// repositories production reads them from.
    pub async fn plant(&self, app: &App) -> anyhow::Result<Live> {
        let main = SkillKey::parse("main").map_err(|e| anyhow!("{e:?}"))?;
        if !self.skills.is_empty() {
            let skills = self
                .skills
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let level = SkillLevel::new(s.level)
                        .map_err(|e| anyhow!("skill level of {}: {e:?}", s.key))?;
                    Ok(Skill {
                        key: SkillKey::parse(&s.key).map_err(|e| anyhow!("{}: {e:?}", s.key))?,
                        branch_key: main.clone(),
                        name: s.name.clone(),
                        description: s.description.clone(),
                        position: u32::try_from(i)?,
                        status: SkillStatus::Active,
                        level,
                        peak_level: level,
                        estimated: false,
                        last_checked_at: None,
                        level_changed_at: None,
                        recheck_due_at: None,
                        last_demoted_at: None,
                    })
                })
                .collect::<anyhow::Result<Vec<_>>>()?;
            // Built by hand: a decomposition proposal has to be 4-10 skills,
            // and a case needs only the ones it talks about.
            let branch = SkillBranch {
                key: main,
                name: "Main".to_owned(),
                position: 0,
                status: if self.mode == TutorMode::Diagnostic {
                    BranchStatus::Diagnosing
                } else {
                    BranchStatus::Learning
                },
                skills,
            };
            SqliteSkillRepository::new(app.pool.clone())
                .replace_tree(UserId::OWNER, app.topic, &[branch])
                .await
                .map_err(|e| anyhow!("skills: {e:?}"))?;
        }
        let repo = SqliteTutorSessionRepository::new(app.pool.clone());
        let now = OffsetDateTime::now_utc();
        let id = TutorSessionId::new(uuid::Uuid::now_v7());
        // A diagnostic places the skills of one branch: the case's map is it.
        let session = if self.mode == TutorMode::Diagnostic {
            TutorSession::diagnostic(
                id,
                app.topic,
                SkillKey::parse("main").map_err(|e| anyhow!("{e:?}"))?,
                OpenedFrom::Topic,
                now,
            )
        } else if let Some(a) = &self.assessment {
            let plan = a
                .plan
                .iter()
                .map(|k| SkillKey::parse(k).map_err(|e| anyhow!("{k}: {e:?}")))
                .collect::<anyhow::Result<Vec<_>>>()?;
            // As `start_branch_assessment` and `start_final_assessment` build it.
            let (kind, branch) = if a.problem.is_some() {
                (AssessmentKind::Final, None)
            } else {
                (
                    AssessmentKind::Branch,
                    Some(SkillKey::parse("main").map_err(|e| anyhow!("{e:?}"))?),
                )
            };
            TutorSession::assessment(
                id,
                app.topic,
                kind,
                branch,
                OpenedFrom::NextStep,
                a.problem.is_some(),
                now,
            )
            .and_then(|s| s.with_plan(plan))
            .map_err(|e| anyhow!("{e}"))?
        } else {
            TutorSession::new(id, app.topic, self.mode, OpenedFrom::Topic, now)
                .map_err(|e| anyhow!("{e}"))?
        };
        repo.create_session(UserId::OWNER, &session)
            .await
            .map_err(|e| anyhow!("session: {e:?}"))?;
        // The job of a final assessment is done: its problem is stored and the
        // session is active, as `finish_preparation` leaves it.
        if let Some(problem) = self.assessment.as_ref().and_then(|a| a.problem.as_ref()) {
            repo.activate_with_problem(UserId::OWNER, session.id, problem, now)
                .await
                .map_err(|e| anyhow!("problem: {e:?}"))?;
        }
        if let Some((kind, key, probe)) = &self.first {
            let description = self
                .skills
                .iter()
                .find(|s| &s.key == key)
                .map_or_else(String::new, |s| s.description.clone());
            let plan = SlotPlan {
                kind: *kind,
                skill_key: Some(SkillKey::parse(key).map_err(|e| anyhow!("{e:?}"))?),
                difficulty: None,
                probe: *probe,
                prepared_text: None,
                // The text production writes for a surprise question.
                rubric: Some(application::surprise_rubric(&description, *probe)),
                rubric_points: Vec::new(),
            };
            let mut slot = Slot::new(SlotId::new(uuid::Uuid::now_v7()), session.id, 0, plan, now)
                .map_err(|e| anyhow!("{e}"))?;
            if self.asked {
                slot.mark_asked(now - ASKED_AGO)
                    .map_err(|e| anyhow!("{e}"))?;
            }
            repo.create_slot(UserId::OWNER, &slot)
                .await
                .map_err(|e| anyhow!("slot: {e:?}"))?;
        }
        Ok(Live {
            session: session.id,
            names: self.labels.clone(),
            mode: self.mode,
        })
    }
}

/// The session of a running case.
#[derive(Debug, Clone)]
pub struct Live {
    session: TutorSessionId,
    names: Vec<String>,
    pub mode: TutorMode,
}

impl Live {
    /// The status of the session now (`active`, `finished`...).
    pub async fn status(&self, app: &App) -> anyhow::Result<String> {
        let session = SqliteTutorSessionRepository::new(app.pool.clone())
            .get_session(UserId::OWNER, self.session)
            .await
            .map_err(|e| anyhow!("session: {e:?}"))?
            .context("the session is gone")?;
        Ok(session.status.as_str().to_owned())
    }

    /// The labels of the slots that exist now: the label at position N is the
    /// id of the slot at position N.
    pub async fn labels(&self, app: &App) -> anyhow::Result<Labels> {
        let slots = SqliteTutorSessionRepository::new(app.pool.clone())
            .slots(UserId::OWNER, self.session)
            .await
            .map_err(|e| anyhow!("slots: {e:?}"))?;
        Ok(Labels(
            slots
                .into_iter()
                .filter_map(|s| {
                    let label = self.names.get(usize::try_from(s.position).ok()?)?;
                    Some((s.id.to_string(), label.clone()))
                })
                .collect(),
        ))
    }
}

/// Real slot ids and the labels the case gave them.
#[derive(Debug, Clone, Default)]
pub struct Labels(Vec<(String, String)>);

impl Labels {
    fn text(&self, s: &str) -> String {
        self.0
            .iter()
            .fold(s.to_owned(), |acc, (id, label)| acc.replace(id, label))
    }

    /// `value` with every real slot id replaced by its label.
    #[must_use]
    pub fn apply(&self, value: &Value) -> Value {
        match value {
            Value::String(s) => Value::String(self.text(s)),
            Value::Array(a) => Value::Array(a.iter().map(|v| self.apply(v)).collect()),
            Value::Object(o) => {
                Value::Object(o.iter().map(|(k, v)| (k.clone(), self.apply(v))).collect())
            }
            other => other.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::llm::{LlmMessage, MessageRole};

    struct Never;

    #[async_trait]
    impl LlmProvider for Never {
        fn capabilities(&self, _: LlmRole) -> LlmCapabilities {
            panic!("the inner provider must not be asked");
        }
        async fn stream(&self, _: LlmRequest) -> Result<Box<dyn LlmEventStream>, LlmError> {
            panic!("the inner provider must not be asked");
        }
    }

    fn grader_request() -> LlmRequest {
        let mut r = LlmRequest::new(LlmRole::Grader, "t");
        r.messages = vec![LlmMessage::text(MessageRole::User, "x")];
        r
    }

    fn grade(say: Say, feedback: Option<&str>) -> ScriptedGrade {
        ScriptedGrade {
            say,
            feedback: feedback.map(str::to_owned),
        }
    }

    #[tokio::test]
    async fn the_grader_follows_the_script_and_never_reaches_the_inner_provider() {
        let g = ScriptedGrader::new(
            Arc::new(Never),
            vec![
                grade(Say::Partial, Some("Manca il perché.")),
                grade(Say::Pending, None),
                grade(Say::Correct, None),
            ],
        );
        let first = g.complete(grader_request()).await.unwrap();
        let text = first.message.parts.iter().find_map(|p| match p {
            domain::llm::Part::Text(t) => Some(t.clone()),
            _ => None,
        });
        let json: Value = serde_json::from_str(&text.unwrap()).unwrap();
        assert_eq!(json["verdict"], "partial");
        assert_eq!(json["feedback"], "Manca il perché.");
        // A pending verdict is a provider error that is not retried.
        assert!(matches!(
            g.complete(grader_request()).await,
            Err(LlmError::Unsupported(_))
        ));
        // Without feedback in the case the output is still valid.
        let third = g.complete(grader_request()).await.unwrap();
        assert!(third.message.parts.iter().any(
            |p| matches!(p, domain::llm::Part::Text(t) if t.contains("\"verdict\":\"correct\"") && t.contains("\"feedback\":\"Risposta valutata.\""))
        ));
        // The script is spent: the real Grader is not asked either.
        assert!(g.complete(grader_request()).await.is_err());
    }

    fn case(raw: Value) -> Case {
        Case {
            id: "c".into(),
            raw,
        }
    }

    #[test]
    fn only_the_production_modes_are_seeded_here() {
        for mode in PRODUCTION_MODES {
            assert!(is_production(&case(json!({"mode": mode}))));
        }
        assert!(!is_production(&case(json!({}))));
        assert!(SessionSeed::of(&case(json!({}))).unwrap().is_none());
    }

    #[test]
    fn a_skill_map_line_that_is_not_in_the_production_format_is_refused() {
        let raw = json!({"mode": "free", "skill_map": ["- ownership: level 1"]});
        let e = SessionSeed::of(&case(raw)).unwrap_err().to_string();
        assert!(e.contains("skill_map"), "{e}");
    }

    #[test]
    fn a_slot_without_a_label_is_refused() {
        for slot in [json!({"kind": "surprise"}), json!({"slot_id": " "})] {
            let raw = json!({"mode": "surprise", "slots": [slot]});
            let e = SessionSeed::of(&case(raw)).unwrap_err().to_string();
            assert!(e.contains("label") || e.contains("skill"), "{e}");
        }
        let raw = json!({"mode": "surprise", "slots": [{"slot_id": "", "kind": "surprise",
            "skill": {"key": "k"}, "grade": {"verdict": "correct"}}]});
        assert!(
            SessionSeed::of(&case(raw))
                .unwrap_err()
                .to_string()
                .contains("label")
        );
    }

    #[test]
    fn interview_and_free_take_no_slots() {
        for mode in ["interview", "free"] {
            for extra in [json!({"slots": []}), json!({"pending_slot": "s1"})] {
                let mut raw = json!({"mode": mode});
                raw.as_object_mut()
                    .unwrap()
                    .extend(extra.as_object().unwrap().clone());
                let e = SessionSeed::of(&case(raw)).unwrap_err().to_string();
                assert!(e.contains(mode), "{e}");
            }
        }
    }

    #[test]
    fn a_probe_is_an_enum_value_or_standard() {
        assert_eq!(probe_of(Some("edge_case")), Probe::EdgeCase);
        assert_eq!(probe_of(Some("teach_back")), Probe::TeachBack);
        assert_eq!(probe_of(Some("Che cosa vuol dire.")), Probe::Standard);
        // A misspelling is warned about, and still standard.
        assert_eq!(probe_of(Some("teachback")), Probe::Standard);
        assert_eq!(probe_of(None), Probe::Standard);
    }

    #[test]
    fn labels_replace_real_ids_wherever_they_appear() {
        let labels = Labels(vec![("0194-aa".to_owned(), "s1".to_owned())]);
        let out = labels.apply(&json!({"slot_id": "0194-aa", "n": [1, "x 0194-aa y"]}));
        assert_eq!(out, json!({"slot_id": "s1", "n": [1, "x s1 y"]}));
    }

    fn assessment(slots: &Value, pending: Option<&str>) -> anyhow::Result<Option<SessionSeed>> {
        let mut raw = json!({"mode": "assessment", "slots": slots});
        if let Some(p) = pending {
            raw["pending_slot"] = json!(p);
        }
        SessionSeed::of(&case(raw))
    }

    fn slot(id: &str, kind: &str, key: &str) -> Value {
        json!({"slot_id": id, "kind": kind, "skill": {"key": key}, "grade": {"verdict": "correct"}})
    }

    #[test]
    fn a_branch_assessment_plans_its_skills_and_asks_the_first_slot_if_pending() {
        let slots = json!([
            slot("a1", "branch", "borrowing"),
            slot("a2", "branch", "lifetimes")
        ]);
        let seed = assessment(&slots, Some("a1")).unwrap().unwrap();
        let a = seed.assessment.as_ref().unwrap();
        assert_eq!(a.plan, ["borrowing", "lifetimes"]);
        assert!(a.problem.is_none());
        assert!(matches!(seed.first, Some((SlotKind::Branch, ref k, _)) if k == "borrowing"));
        // Without a pending slot production makes every slot.
        assert!(assessment(&slots, None).unwrap().unwrap().first.is_none());
    }

    #[test]
    fn a_final_assessment_keeps_its_problem_for_the_session_and_no_slot() {
        let slots = json!([{"slot_id": "f1", "kind": "integrated", "skill": null,
            "prepared_text": "Fix it.", "grade": {"verdict": "pending"}}]);
        let seed = assessment(&slots, None).unwrap().unwrap();
        let a = seed.assessment.as_ref().unwrap();
        assert_eq!(a.plan.len(), 0);
        let problem = a.problem.as_ref().unwrap();
        assert_eq!(problem.text, "Fix it.");
        assert!((2..=6).contains(&problem.points.len()));
        assert!(seed.first.is_none());
    }

    #[test]
    fn inconsistent_assessment_cases_are_refused() {
        let integrated = json!({"slot_id": "f1", "kind": "integrated", "skill": null,
            "prepared_text": "x", "grade": {"verdict": "pending"}});
        // The problem comes after the skills, and cannot be the pending slot.
        let before = json!([integrated.clone(), slot("f2", "final_skill", "k")]);
        assert!(assessment(&before, None).is_err());
        assert!(assessment(&json!([integrated.clone()]), Some("f1")).is_err());
        // A branch slot does not belong to a final assessment.
        let mixed = json!([slot("a1", "branch", "k"), integrated]);
        assert!(assessment(&mixed, None).is_err());
        // A final assessment without a problem has nothing to ask last.
        assert!(assessment(&json!([slot("f1", "final_skill", "k")]), None).is_err());
    }
}
