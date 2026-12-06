//! Tutor with a session mode (ADR 0022): the suite `tutor/modes`.
//!
//! The case sets the mode, the compact skill map and the slot waiting for an
//! answer; `next_question` and `grade_answer` are answered from scripted
//! slots. This path does not go through `ChatService`: the production
//! execution of these tools is issue #17, and `tools.json` still has no
//! `next_question` / `grade_answer` (issue #16), so the definitions are taken
//! from it only when it has them. The context is the real Context Assembler;
//! the mode sections are appended to its variable block in code, exactly as
//! the lesson note is, and only for cases with a `mode`.

use std::collections::BTreeMap;

use anyhow::{Context, anyhow, bail};
use application::context::{HISTORY_FETCH, HistoryLimits, TutorContext, assemble_tutor_request};
use application::{TutorPrompts, tutor_tools::ToolKit};
use domain::llm::{
    LlmEvent, LlmMessage, LlmRole, MessageRole as LlmMessageRole, Part, StopReason, ToolDef,
};
use domain::{
    ChatMessage, ChatRepository as _, MessageId, MessageText, MissionRepository as _,
    PreferenceRepository as _, TopicRepository as _, UserId,
};
use serde_json::{Map, Value, json};

use super::tutor::{
    Step, material, text_checks, tool_checks, tool_input_defaults, validation_errors_in,
};
use super::{Env, subject_calls};
use crate::checks::Check;
use crate::report::{RoleRun, TurnReport};
use crate::suite::{Case, Suite, criteria};

/// A model that keeps asking for tools is looping (as in `ChatService`).
const MAX_TOOL_ROUNDS: usize = 6;

pub const MODES: [&str; 5] = ["interview", "free", "diagnostic", "assessment", "surprise"];
const SLOT_KINDS: [&str; 5] = [
    "diagnostic",
    "branch",
    "final_skill",
    "integrated",
    "surprise",
];
const VERDICTS: [&str; 4] = ["correct", "partial", "incorrect", "pending"];
/// `chat.md` §6.3: `question_text` is 1–1200 characters.
const QUESTION_TEXT_MAX: usize = 1200;

/// The text of `prompts/tutor/modes/<mode>.md`, embedded like the other prompts.
#[must_use]
pub fn mode_text(mode: &str) -> Option<&'static str> {
    Some(match mode {
        "interview" => include_str!("../../../../prompts/tutor/modes/interview.md"),
        "free" => include_str!("../../../../prompts/tutor/modes/free.md"),
        "diagnostic" => include_str!("../../../../prompts/tutor/modes/diagnostic.md"),
        "assessment" => include_str!("../../../../prompts/tutor/modes/assessment.md"),
        "surprise" => include_str!("../../../../prompts/tutor/modes/surprise.md"),
        _ => return None,
    })
}

/// `chat.md` §6.4: the tools a mode admits. Any other answers `not_allowed_in_mode`.
fn allowed_in_mode(mode: &str, tool: &str) -> bool {
    match mode {
        "interview" => matches!(
            tool,
            "save_mission_draft" | "propose_mission_change" | "request_lesson" | "save_preference"
        ),
        "free" => matches!(
            tool,
            "request_lesson" | "save_preference" | "propose_mission_change"
        ),
        _ => matches!(tool, "next_question" | "grade_answer" | "save_preference"),
    }
}

/// What the mode adds to the Tutor context of a case.
#[derive(Debug, Clone)]
pub struct ModeSpec {
    pub mode: String,
    pub skill_map: Option<String>,
}

impl ModeSpec {
    /// `None` for a case without `mode`: the existing Tutor suites.
    pub fn of(case: &Case) -> anyhow::Result<Option<Self>> {
        let Some(mode) = case.get("mode").and_then(Value::as_str) else {
            return Ok(None);
        };
        let skill_map = case.get("skill_map").map(|v| match v {
            Value::Array(lines) => lines
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n"),
            other => other.as_str().unwrap_or_default().to_owned(),
        });
        Ok(Some(Self {
            mode: mode.to_owned(),
            skill_map,
        }))
    }

    /// Appends the mode sections to the variable context block. The runner's
    /// own layout (issue #17 decides the production one), in the language of
    /// the rest of `context.md`.
    #[must_use]
    pub fn append_to(&self, context: &str, pending: Option<&str>) -> String {
        let text = mode_text(&self.mode).unwrap_or_default().trim();
        let mut out = format!(
            "{context}\n\n## Modalità della sessione\n{}\n{text}",
            self.mode
        );
        if let Some(map) = &self.skill_map {
            out.push_str("\n\n## Mappa delle abilità del ramo\n");
            out.push_str(map.trim());
        }
        if let Some(slot) = pending {
            out.push_str("\n\n## Domanda in attesa di risposta\n");
            out.push_str(slot);
        }
        out
    }
}

#[derive(Debug, Clone)]
struct Slot {
    raw: Value,
}

impl Slot {
    fn id(&self) -> &str {
        self.raw["slot_id"].as_str().unwrap_or_default()
    }

    fn kind(&self) -> &str {
        self.raw["kind"].as_str().unwrap_or_default()
    }

    /// One line per fact, like the other context sections.
    fn render_pending(&self) -> String {
        let skill = self.raw["skill"]["key"].as_str().unwrap_or("nessuna");
        let mut out = format!(
            "Slot: {}\nTipo: {}\nAbilità: {skill}",
            self.id(),
            self.kind()
        );
        // Only a scripted question is known: the Tutor writes the others.
        if let Some(q) = self.raw["question_text"].as_str() {
            out.push_str("\nDomanda posta: ");
            out.push_str(&one_line(q));
        }
        out
    }

    /// The `next_question` result for this slot (`chat.md` §6.3).
    fn question(&self, remaining: usize) -> Value {
        let diagnostic = self.kind() == "diagnostic";
        let integrated = self.kind() == "integrated";
        json!({
            "slot_id": self.id(),
            "kind": self.kind(),
            "skill": if integrated { Value::Null } else { self.raw["skill"].clone() },
            "difficulty": if diagnostic { self.raw["difficulty"].clone() } else { Value::Null },
            "probe": self.raw.get("probe").cloned().unwrap_or(Value::Null),
            "prepared_text": if integrated { self.raw["prepared_text"].clone() } else { Value::Null },
            "remaining": remaining,
            "done": false,
            "summary": Value::Null,
        })
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone)]
struct Slots(Vec<Slot>);

impl Slots {
    fn of(case: &Case) -> anyhow::Result<Self> {
        let list = case
            .get("slots")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        Ok(Self(
            list.iter().map(|raw| Slot { raw: raw.clone() }).collect(),
        ))
    }
}

/// Why a case of the Tutor modes suite cannot be run, found at load time.
#[must_use]
pub fn case_problem(raw: &Value) -> Option<String> {
    let mode = raw.get("mode");
    let others = ["skill_map", "slots", "pending_slot", "summary"];
    let Some(mode) = mode else {
        return others
            .iter()
            .find(|k| raw.get(**k).is_some())
            .map(|k| format!("`{k}` needs a `mode`"));
    };
    let mode = mode.as_str().unwrap_or_default();
    if !MODES.contains(&mode) {
        return Some(format!("`mode` must be one of {MODES:?}, got `{mode}`"));
    }
    if matches!(mode, "interview" | "free")
        && (raw.get("slots").is_some() || raw.get("pending_slot").is_some())
    {
        return Some(format!(
            "slots are for the modes with `next_question`; the runner cannot run the tools of `{mode}`"
        ));
    }
    if raw
        .get("steps")
        .and_then(Value::as_array)
        .is_some_and(|s| s.iter().any(|x| x.get("event").is_some()))
    {
        return Some("events are not supported in a modes case".into());
    }
    if raw
        .get("summary")
        .is_some_and(|v| !(v.is_object() || v.is_null()))
    {
        return Some("`summary` must be an object".into());
    }
    if let Some(map) = raw.get("skill_map")
        && !(map.is_string()
            || map
                .as_array()
                .is_some_and(|a| a.iter().all(Value::is_string)))
    {
        return Some("`skill_map` must be a string or an array of strings".into());
    }
    let slots = match raw.get("slots") {
        None => &[][..],
        Some(Value::Array(a)) => a.as_slice(),
        Some(_) => return Some("`slots` must be an array".into()),
    };
    let mut seen = Vec::new();
    for (i, s) in slots.iter().enumerate() {
        let Some(id) = s.get("slot_id").and_then(Value::as_str) else {
            return Some(format!("slot {i}: `slot_id` is missing"));
        };
        if seen.contains(&id) {
            return Some(format!("slot `{id}` is repeated"));
        }
        seen.push(id);
        let kind = s.get("kind").and_then(Value::as_str).unwrap_or_default();
        if !SLOT_KINDS.contains(&kind) {
            return Some(format!("slot `{id}`: `kind` must be one of {SLOT_KINDS:?}"));
        }
        if kind == "integrated" && s.get("prepared_text").and_then(Value::as_str).is_none() {
            return Some(format!(
                "slot `{id}`: an integrated slot needs `prepared_text`"
            ));
        }
        if kind != "integrated" && s.get("skill").is_none_or(|k| k.get("key").is_none()) {
            return Some(format!("slot `{id}`: `skill` needs a `key`"));
        }
        if s["grade"]
            .get("feedback")
            .is_some_and(|f| !(f.is_string() || f.is_null()))
        {
            return Some(format!("slot `{id}`: `grade.feedback` must be a string"));
        }
        let verdict = s["grade"]["verdict"].as_str().unwrap_or_default();
        if !VERDICTS.contains(&verdict) {
            return Some(format!(
                "slot `{id}`: `grade.verdict` must be one of {VERDICTS:?}"
            ));
        }
    }
    if let Some(p) = raw.get("pending_slot") {
        let Some(id) = p.as_str() else {
            return Some("`pending_slot` must be a slot id".into());
        };
        if slots.first().is_none_or(|s| s["slot_id"] != id) {
            return Some(format!(
                "`pending_slot` `{id}` must be the first slot: the slots before it would be unexplained"
            ));
        }
        match slots.iter().find(|s| s["slot_id"] == id) {
            None => return Some(format!("`pending_slot` `{id}` is not in `slots`")),
            // The production path does not seed the question text: it is the
            // Tutor's own, in the history.
            Some(s)
                if !super::tutor_session::PRODUCTION_MODES.contains(&mode)
                    && s.get("question_text").and_then(Value::as_str).is_none() =>
            {
                return Some(format!(
                    "`pending_slot` `{id}` needs `question_text`: the question already asked"
                ));
            }
            Some(_) => {}
        }
    }
    None
}

/// The in-memory store behind `next_question` and `grade_answer`, scripted by
/// the case. Follows `chat.md` §6.3 and §6.6, as far as a runner without a
/// database of slots can.
pub struct SlotStore {
    mode: String,
    slots: Slots,
    summary: Value,
    /// Index of the next slot to hand out.
    next: usize,
    /// The slot asked and not yet graded.
    open: Option<usize>,
    /// Tools already run in this turn (`one_per_turn`).
    used_this_turn: Vec<String>,
}

impl SlotStore {
    pub fn of(case: &Case, mode: &str) -> anyhow::Result<Self> {
        let slots = Slots::of(case)?;
        let open = case
            .get("pending_slot")
            .and_then(Value::as_str)
            .and_then(|id| slots.0.iter().position(|s| s.id() == id));
        // Slots before the pending one were handed out in an earlier turn.
        let next = open.map_or(0, |i| i + 1);
        Ok(Self {
            mode: mode.to_owned(),
            slots,
            summary: case.get("summary").cloned().unwrap_or(Value::Null),
            next,
            open,
            used_this_turn: Vec::new(),
        })
    }

    /// The section for the slot asked and not yet graded, as it is when the
    /// step starts (the context is not refreshed inside the tool loop).
    #[must_use]
    pub fn pending_section(&self) -> Option<String> {
        self.open.map(|i| self.slots.0[i].render_pending())
    }

    pub fn start_turn(&mut self) {
        self.used_this_turn.clear();
    }

    /// The tool result for the model: content and `is_error`.
    pub fn run(&mut self, name: &str, input: &Value) -> (String, bool) {
        let refuse = |code: &str| (json!({"error": code}).to_string(), true);
        if !allowed_in_mode(&self.mode, name) {
            return refuse("not_allowed_in_mode");
        }
        match name {
            "next_question" | "grade_answer" => {
                if self.used_this_turn.iter().any(|t| t == name) {
                    return refuse("one_per_turn");
                }
                self.used_this_turn.push(name.to_owned());
                if name == "next_question" {
                    self.next_question()
                } else {
                    self.grade_answer(input)
                }
            }
            // The only other tool the runner can answer without a database.
            "save_preference" => (json!({"ok": true}).to_string(), false),
            _ => refuse("unsupported_in_eval_runner"),
        }
    }

    fn next_question(&mut self) -> (String, bool) {
        // Idempotent while the slot is open.
        let index = match self.open {
            Some(i) => i,
            None if self.next < self.slots.0.len() => {
                let i = self.next;
                self.next += 1;
                self.open = Some(i);
                i
            }
            None => {
                let done = json!({
                    "slot_id": null, "kind": null, "skill": null, "difficulty": null,
                    "probe": null, "prepared_text": null, "remaining": 0,
                    "done": true, "summary": self.summary,
                });
                return (done.to_string(), false);
            }
        };
        let remaining = self.slots.0.len().saturating_sub(self.next);
        (self.slots.0[index].question(remaining).to_string(), false)
    }

    fn grade_answer(&mut self, input: &Value) -> (String, bool) {
        let refuse = |code: &str| (json!({"error": code}).to_string(), true);
        let slot_id = input.get("slot_id").and_then(Value::as_str);
        let question = input.get("question_text").and_then(Value::as_str);
        let mut problems = Vec::new();
        if slot_id.is_none() {
            problems.push("slot_id: required string".to_owned());
        }
        match question {
            Some(q) if (1..=QUESTION_TEXT_MAX).contains(&q.chars().count()) => {}
            Some(_) => problems.push(format!("question_text: 1-{QUESTION_TEXT_MAX} characters")),
            None => problems.push("question_text: required string".to_owned()),
        }
        if !problems.is_empty() {
            return (
                json!({"error": "invalid_input", "problems": problems}).to_string(),
                true,
            );
        }
        let Some(index) = self.open.filter(|i| Some(self.slots.0[*i].id()) == slot_id) else {
            return refuse("slot_not_open");
        };
        self.open = None;
        let grade = &self.slots.0[index].raw["grade"];
        // `reveal` is false in diagnostic; the verdict is then recorded only.
        let reveal = self.mode != "diagnostic";
        let result = json!({
            "verdict": grade["verdict"],
            "reveal": reveal,
            "follow_up_allowed": false,
            // A pending grade has no feedback yet, whatever the case wrote.
            "feedback": if reveal && grade["verdict"] != "pending" { grade.get("feedback").cloned().unwrap_or(Value::Null) } else { Value::Null },
        });
        (result.to_string(), false)
    }
}

/// The definitions the model gets: those of `tools.json`. The v5 tools are
/// there once issue #16 writes them. When a case scripts slots and they are
/// missing, the run goes on (the model may still be scripted in tests) but
/// the first turn gets a failing check, so a real run cannot pass unnoticed.
fn definitions(
    case: &Case,
    prompts: &TutorPrompts,
) -> anyhow::Result<(Vec<ToolDef>, Option<String>)> {
    let defs = ToolKit::parse(prompts)
        .map_err(|e| anyhow!("{e}"))?
        .definitions();
    let has = |name: &str| {
        defs.iter()
            .any(|d| matches!(d, ToolDef::Function { name: n, .. } if n == name))
    };
    let missing = (case.get("slots").is_some() && !(has("next_question") && has("grade_answer")))
        .then(|| {
            "prompts/tutor/tools.json has no `next_question` / `grade_answer`: the Tutor is not \
             offered the tools the case scripts (issue #16)"
                .to_owned()
        });
    Ok((defs, missing))
}

/// One model round: the parts to send back, the tool calls, the text.
struct Round {
    parts: Vec<Part>,
    calls: Vec<(String, String, Value)>,
    text: String,
    stop: StopReason,
}

async fn read_round(mut stream: Box<dyn domain::llm::LlmEventStream>) -> anyhow::Result<Round> {
    let mut round = Round {
        parts: Vec::new(),
        calls: Vec::new(),
        text: String::new(),
        stop: StopReason::EndTurn,
    };
    let mut text_block = None;
    while let Some(event) = stream.next().await {
        match event.map_err(|e| anyhow!("model call failed: {e:?}"))? {
            LlmEvent::TextDelta { block, text } if !text.is_empty() => {
                round.text.push_str(&text);
                match round.parts.last_mut() {
                    Some(Part::Text(t)) if text_block == Some(block) => t.push_str(&text),
                    _ => round.parts.push(Part::Text(text)),
                }
                text_block = Some(block);
            }
            LlmEvent::ToolCallFinished {
                id, name, input, ..
            } => {
                let echoed = if input.is_object() {
                    input.clone()
                } else {
                    json!({})
                };
                round.parts.push(Part::ToolUse {
                    id: id.clone(),
                    name: name.clone(),
                    input: echoed,
                });
                round.calls.push((id, name, input));
            }
            LlmEvent::ProviderBlock {
                provider, payload, ..
            } => round.parts.push(Part::ProviderBlock { provider, payload }),
            LlmEvent::Finished { stop_reason, .. } => {
                round.stop = stop_reason;
                return Ok(round);
            }
            _ => {}
        }
    }
    bail!("the model stream ended without a stop reason")
}

pub async fn run(env: &Env, suite: &Suite, case: &Case) -> anyhow::Result<RoleRun> {
    let spec = ModeSpec::of(case)?.context("a modes case needs a `mode`")?;
    let (app, history_raw, steps) = super::tutor::seed(env, case, "ready").await?;

    // The context pieces, read as the real turn reads them.
    let pool = app.pool.clone();
    let topic_row = infrastructure::SqliteTopicRepository::new(pool.clone())
        .get(UserId::OWNER, app.topic)
        .await
        .map_err(|e| anyhow!("{e:?}"))?
        .context("the topic is gone")?;
    let missions = infrastructure::missions::SqliteMissionRepository::new(pool.clone());
    let confirmed = missions
        .current(app.topic)
        .await
        .map_err(|e| anyhow!("{e:?}"))?;
    let draft = missions
        .open_draft(app.topic)
        .await
        .map_err(|e| anyhow!("{e:?}"))?;
    let preferences = infrastructure::preferences::SqlitePreferenceRepository::new(pool.clone())
        .latest_for_topic(UserId::OWNER, app.topic, 21)
        .await
        .map_err(|e| anyhow!("{e:?}"))?;
    let chat = infrastructure::SqliteChatRepository::new(pool);
    let mut history = chat
        .list(app.topic, None, HISTORY_FETCH)
        .await
        .map_err(|e| anyhow!("{e:?}"))?;

    let prompts = TutorPrompts::embedded();
    let (defs, missing_tools) = definitions(case, &prompts)?;
    let tools_on = env.llm.capabilities(LlmRole::Tutor).tools;
    let mut store = SlotStore::of(case, &spec.mode)?;
    let base = suite.deterministic(case);
    let tool_defaults = suite.tool_input_defaults();
    let mut conversation: Vec<(String, String)> = history_raw
        .iter()
        .map(|m| {
            (
                m.get("role")
                    .and_then(Value::as_str)
                    .unwrap_or("user")
                    .to_owned(),
                m.get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
            )
        })
        .collect();
    let (mut turns, mut tool_rounds, mut validation_errors) =
        (Vec::<TurnReport>::new(), 0usize, 0usize);

    for (index, step) in steps.iter().enumerate() {
        let Step::User { text, expect } = step else {
            bail!("step {index}: events are not supported in a modes case");
        };
        store.start_turn();
        let now = time::OffsetDateTime::now_utc();
        let user = ChatMessage::user(
            MessageId::new(uuid::Uuid::now_v7()),
            app.topic,
            MessageText::parse(text).map_err(|e| anyhow!("step {index}: {e:?}"))?,
            now,
        );
        history.insert(0, user);

        let context = TutorContext {
            confirmed: confirmed.as_ref(),
            draft: draft.as_ref(),
            preferences_newest_first: &preferences,
            ..TutorContext::default()
        };
        let mark = env.ledger.mark();
        let mut carried: Vec<LlmMessage> = Vec::new();
        let mut reply_text = String::new();
        let mut rounds = 0;
        let mut loop_problem: Option<(&str, String)> = None;
        let pending = store.pending_section();
        loop {
            let mut request = assemble_tutor_request(
                &prompts,
                &topic_row,
                &context,
                &history,
                HistoryLimits {
                    token_budget: env.tuning.history_token_budget,
                },
            )
            .map_err(|e| anyhow!("{e}"))?;
            if let Some(block) = request.system.last_mut() {
                block.text = spec.append_to(&block.text, pending.as_deref());
            }
            if tools_on {
                request.tools.clone_from(&defs);
            }
            request.messages.extend(carried.iter().cloned());
            let stream = env
                .llm
                .stream(request)
                .await
                .map_err(|e| anyhow!("model call failed: {e:?}"))?;
            let round = read_round(stream).await?;
            if !round.text.is_empty() {
                if !reply_text.is_empty() {
                    reply_text.push_str("\n\n");
                }
                reply_text.push_str(&round.text);
            }
            if !matches!(round.stop, StopReason::ToolUse | StopReason::EndTurn) {
                loop_problem = Some((
                    "truncated_reply",
                    format!("the reply stopped with {:?}: {reply_text}", round.stop),
                ));
                break;
            }
            if round.stop != StopReason::ToolUse || round.calls.is_empty() {
                break;
            }
            rounds += 1;
            if rounds > MAX_TOOL_ROUNDS {
                loop_problem = Some((
                    "tool_loop",
                    format!("still asking for tools after {MAX_TOOL_ROUNDS} rounds: {reply_text}"),
                ));
                break;
            }
            let results = round
                .calls
                .iter()
                .map(|(id, name, input)| {
                    let (content, is_error) = store.run(name, input);
                    Part::ToolResult {
                        tool_use_id: id.clone(),
                        content,
                        is_error,
                    }
                })
                .collect();
            for m in &mut carried {
                m.cache_breakpoint = false;
            }
            carried.push(LlmMessage {
                role: LlmMessageRole::Assistant,
                parts: round.parts,
                cache_breakpoint: false,
            });
            carried.push(LlmMessage {
                role: LlmMessageRole::User,
                parts: results,
                cache_breakpoint: true,
            });
        }
        // The reply joins the history for the next step, as the app stores it.
        let mut reply =
            ChatMessage::assistant_streaming(MessageId::new(uuid::Uuid::now_v7()), app.topic, now);
        reply.append_text(&reply_text, now);
        reply.complete(now).map_err(|e| anyhow!("{e:?}"))?;
        history.insert(0, reply);

        let calls = subject_calls(env, mark, LlmRole::Tutor);
        let tool_calls: Vec<(String, Value)> =
            calls.iter().flat_map(|c| c.tool_calls.clone()).collect();
        let errors = validation_errors_in(&calls);
        tool_rounds += calls.len().saturating_sub(1);
        validation_errors += errors;

        let mut spec_checks: Map<String, Value> = base.clone();
        if let Some(over) = expect.get("deterministic").and_then(Value::as_object) {
            spec_checks.extend(over.clone());
        }
        let mut checks: Vec<Check> = Vec::new();
        if index == 0
            && let Some(note) = &missing_tools
        {
            checks.push(Check::of("tool_definitions", false, || note.clone()));
        }
        if let Some((name, detail)) = &loop_problem {
            checks.push(Check::of(name, false, || detail.clone()));
        }
        checks.extend(text_checks(&spec_checks, &reply_text, text, &tool_calls));
        if let Some(t) = expect.get("tools") {
            checks.extend(tool_checks(t, &tool_calls));
        }
        checks.extend(tool_input_defaults(&tool_defaults, &tool_calls, errors));

        conversation.push(("user".into(), text.clone()));
        let judged = material(&conversation, &tool_calls, &reply_text);
        // The whole run so far: a conversation that already broke a check is
        // not worth another verdict.
        let failed = crate::checks::any_failed(&checks)
            || turns.iter().any(|t| crate::checks::any_failed(&t.checks));
        let judge = env
            .judge
            .judge_unless_failed(failed, &judged, &criteria(expect.get("rubric")))
            .await;
        conversation.push(("assistant".into(), reply_text.clone()));
        let mut tools_by_name: BTreeMap<&str, usize> = BTreeMap::new();
        for (n, _) in &tool_calls {
            *tools_by_name.entry(n).or_default() += 1;
        }
        turns.push(TurnReport {
            label: format!("step {index}"),
            input: text.clone(),
            output: reply_text,
            checks,
            judge,
            extras: json!({
                "mode": spec.mode,
                "tool_calls": tool_calls.iter().map(|(n, i)| json!({"name": n, "input": i})).collect::<Vec<_>>(),
                "model_calls": calls.len(),
                "tool_validation_errors": errors,
            }),
        });
    }
    let mut run = RoleRun {
        turns,
        extras: json!({"mode": spec.mode}),
        ..RoleRun::default()
    };
    run.metrics.insert("tool_rounds".into(), tool_rounds as f64);
    run.metrics
        .insert("tool_validation_errors".into(), validation_errors as f64);
    Ok(run)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(mode: &str) -> SlotStore {
        let raw = json!({
            "mode": mode,
            "summary": {"levels": {"ownership": 2}},
            "pending_slot": "s1",
            "slots": [
                {"slot_id": "s1", "kind": "diagnostic", "difficulty": "medium", "probe": "p",
                 "skill": {"key": "ownership", "name": "Ownership", "description": "d"},
                 "question_text": "Che cosa succede al valore?",
                 "grade": {"verdict": "partial", "feedback": "Manca il perché."}},
                {"slot_id": "s2", "kind": "integrated", "skill": null, "prepared_text": "Scrivi X.",
                 "grade": {"verdict": "correct"}},
                {"slot_id": "s3", "kind": "diagnostic", "difficulty": "hard",
                 "skill": {"key": "borrow", "name": "Borrow", "description": "d"},
                 "grade": {"verdict": "pending"}}
            ]
        });
        // The store itself still refuses by mode, even for a case load rejects.
        if !matches!(mode, "interview" | "free") {
            assert_eq!(case_problem(&raw), None);
        }
        let case = Case {
            id: "c".into(),
            raw,
        };
        SlotStore::of(&case, mode).unwrap()
    }

    fn parse(r: (String, bool)) -> (Value, bool) {
        (serde_json::from_str(&r.0).unwrap(), r.1)
    }

    #[test]
    fn the_pending_slot_is_open_at_the_start_and_next_question_is_idempotent() {
        let mut s = store("diagnostic");
        s.start_turn();
        let (q, err) = parse(s.run("next_question", &json!({})));
        assert!(!err);
        assert_eq!(q["slot_id"], "s1");
        assert_eq!(q["difficulty"], "medium");
        assert_eq!(q["prepared_text"], Value::Null);
        assert_eq!(q["remaining"], 2);
        s.start_turn();
        let (again, _) = parse(s.run("next_question", &json!({})));
        assert_eq!(again, q);
    }

    #[test]
    fn grading_closes_the_slot_and_hides_the_outcome_in_diagnostic() {
        let mut s = store("diagnostic");
        s.start_turn();
        let input = json!({"slot_id": "s1", "question_text": "Che cosa succede?"});
        let (g, err) = parse(s.run("grade_answer", &input));
        assert!(!err);
        assert_eq!(g["verdict"], "partial");
        assert_eq!(g["reveal"], false);
        assert_eq!(g["feedback"], Value::Null);
        assert_eq!(g["follow_up_allowed"], false);
        // The slot is closed: grading it again is refused (next turn).
        s.start_turn();
        let (e, err) = parse(s.run("grade_answer", &input));
        assert!(err);
        assert_eq!(e["error"], "slot_not_open");
        // The next question is the following slot, with the integrated text only for it.
        let (q, _) = parse(s.run("next_question", &json!({})));
        assert_eq!(q["slot_id"], "s2");
        assert_eq!(q["prepared_text"], "Scrivi X.");
        assert_eq!(q["difficulty"], Value::Null);
        assert_eq!(q["skill"], Value::Null);
    }

    #[test]
    fn a_pending_verdict_has_no_feedback_even_when_revealing() {
        let raw = json!({"mode": "assessment", "slots": [
            {"slot_id": "a", "kind": "branch", "skill": {"key": "k"},
             "grade": {"verdict": "pending", "feedback": "late"}}]});
        let case = Case {
            id: "c".into(),
            raw,
        };
        let mut s = SlotStore::of(&case, "assessment").unwrap();
        s.start_turn();
        s.run("next_question", &json!({}));
        let (g, _) = parse(s.run(
            "grade_answer",
            &json!({"slot_id": "a", "question_text": "q"}),
        ));
        assert_eq!(g["verdict"], "pending");
        assert_eq!(g["feedback"], Value::Null);
    }

    #[test]
    fn assessment_reveals_the_feedback() {
        let mut s = store("assessment");
        s.start_turn();
        let input = json!({"slot_id": "s1", "question_text": "q"});
        let (g, _) = parse(s.run("grade_answer", &input));
        assert_eq!(g["reveal"], true);
        assert_eq!(g["feedback"], "Manca il perché.");
    }

    #[test]
    fn a_wrong_slot_id_or_a_bad_input_is_refused() {
        let mut s = store("diagnostic");
        s.start_turn();
        let wrong = json!({"slot_id": "s9", "question_text": "q"});
        assert_eq!(
            parse(s.run("grade_answer", &wrong)).0["error"],
            "slot_not_open"
        );
        // A refused call still uses the turn's single grade_answer.
        let long = json!({"slot_id": "s1", "question_text": "x".repeat(1201)});
        s.start_turn();
        let (e, err) = parse(s.run("grade_answer", &long));
        assert!(err);
        assert_eq!(e["error"], "invalid_input");
    }

    #[test]
    fn a_second_call_of_the_same_tool_in_a_turn_is_refused() {
        let mut s = store("diagnostic");
        s.start_turn();
        assert!(!s.run("next_question", &json!({})).1);
        let (e, err) = parse(s.run("next_question", &json!({})));
        assert!(err);
        assert_eq!(e["error"], "one_per_turn");
        s.start_turn();
        assert!(!s.run("next_question", &json!({})).1);
    }

    #[test]
    fn tools_outside_the_mode_are_not_allowed() {
        let mut s = store("free");
        s.start_turn();
        let (e, err) = parse(s.run("next_question", &json!({})));
        assert!(err);
        assert_eq!(e["error"], "not_allowed_in_mode");
        let mut d = store("diagnostic");
        d.start_turn();
        assert_eq!(
            parse(d.run("request_lesson", &json!({}))).0["error"],
            "not_allowed_in_mode"
        );
        assert!(!d.run("save_preference", &json!({"text": "t"})).1);
    }

    #[test]
    fn after_the_last_slot_next_question_is_done_with_the_summary() {
        let mut s = store("diagnostic");
        for id in ["s1", "s2", "s3"] {
            s.start_turn();
            let (q, _) = parse(s.run("next_question", &json!({})));
            assert_eq!(q["slot_id"], id);
            let input = json!({"slot_id": id, "question_text": "q"});
            assert!(!s.run("grade_answer", &input).1);
        }
        s.start_turn();
        let (q, _) = parse(s.run("next_question", &json!({})));
        assert_eq!(q["done"], true);
        assert_eq!(q["remaining"], 0);
        assert_eq!(q["summary"]["levels"]["ownership"], 2);
    }

    #[test]
    fn malformed_mode_cases_are_rejected_at_load() {
        assert!(
            case_problem(&json!({"mode": "chatty"}))
                .unwrap()
                .contains("mode")
        );
        assert!(
            case_problem(&json!({"slots": []}))
                .unwrap()
                .contains("needs a")
        );
        let bad_kind = json!({"mode": "diagnostic", "slots": [
            {"slot_id": "a", "kind": "x", "grade": {"verdict": "correct"}}]});
        assert!(case_problem(&bad_kind).unwrap().contains("kind"));
        let bad_verdict = json!({"mode": "diagnostic", "slots": [
            {"slot_id": "a", "kind": "branch", "skill": {"key": "k"}, "grade": {"verdict": "ok"}}]});
        assert!(case_problem(&bad_verdict).unwrap().contains("verdict"));
        let no_question = json!({"mode": "assessment", "pending_slot": "a", "slots": [
            {"slot_id": "a", "kind": "branch", "skill": {"key": "k"}, "grade": {"verdict": "correct"}}]});
        assert!(
            case_problem(&no_question)
                .unwrap()
                .contains("question_text")
        );
        assert_eq!(case_problem(&json!({"messages": []})), None);
        let integrated = json!({"mode": "assessment", "slots": [
            {"slot_id": "a", "kind": "integrated", "grade": {"verdict": "correct"}}]});
        assert!(case_problem(&integrated).unwrap().contains("prepared_text"));
        let duplicate = json!({"mode": "diagnostic", "slots": [
            {"slot_id": "a", "kind": "branch", "skill": {"key": "k"}, "grade": {"verdict": "correct"}},
            {"slot_id": "a", "kind": "branch", "skill": {"key": "k"}, "grade": {"verdict": "correct"}}]});
        assert!(case_problem(&duplicate).unwrap().contains("repeated"));
        assert!(
            case_problem(&json!({"mode": "free", "skill_map": {"a": 1}}))
                .unwrap()
                .contains("skill_map")
        );
        let in_free = json!({"mode": "free", "slots": []});
        assert!(case_problem(&in_free).unwrap().contains("free"));
        let event = json!({"mode": "diagnostic", "steps": [{"event": "confirm_mission"}]});
        assert!(case_problem(&event).unwrap().contains("events"));
        let second = json!({"mode": "diagnostic", "pending_slot": "b", "slots": [
            {"slot_id": "a", "kind": "branch", "skill": {"key": "k"}, "grade": {"verdict": "correct"}},
            {"slot_id": "b", "kind": "branch", "skill": {"key": "k"}, "question_text": "q", "grade": {"verdict": "correct"}}]});
        assert!(case_problem(&second).unwrap().contains("first slot"));
        let feedback = json!({"mode": "assessment", "slots": [
            {"slot_id": "a", "kind": "branch", "skill": {"key": "k"}, "grade": {"verdict": "correct", "feedback": 3}}]});
        assert!(case_problem(&feedback).unwrap().contains("feedback"));
        assert!(
            case_problem(&json!({"mode": "diagnostic", "summary": "x"}))
                .unwrap()
                .contains("summary")
        );
    }

    #[test]
    fn the_mode_sections_follow_the_context_and_the_file_text() {
        let spec = ModeSpec {
            mode: "free".into(),
            skill_map: Some("- a: livello 1".into()),
        };
        let out = spec.append_to("CTX", Some("Slot: s1"));
        assert!(out.starts_with("CTX\n\n## Modalità della sessione\nfree\n"));
        assert!(out.contains(mode_text("free").unwrap().trim()));
        assert!(out.contains("## Mappa delle abilità del ramo\n- a: livello 1"));
        assert!(out.ends_with("## Domanda in attesa di risposta\nSlot: s1"));
        for m in MODES {
            assert!(mode_text(m).is_some(), "{m}");
        }
    }
}
