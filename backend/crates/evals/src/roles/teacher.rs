//! Teacher of the voice call.
//!
//! Fidelity gap, on purpose: the runner does not use the backend's call
//! session. It drives the LLM port directly with the per-session prompt and
//! the call tools, and plays the session's and the app's part: scripted
//! learner turns, scripted app messages and tool results. It sees no audio or
//! latency. Format: `backend/evals/README.md`, "Teacher".

use std::fmt::Write as _;

use anyhow::{Context, anyhow, bail};
use application::TeacherPrompts;
use domain::ContentLanguage;
use domain::llm::{
    LlmMessage, LlmProvider, LlmRequest, LlmRole, MessageRole, Part, SystemBlock, ToolChoice,
    ToolDef,
};
use regex::Regex;
use serde_json::{Map, Value, json};

use super::Env;
use crate::checks::{Check, any_failed, patterns, regex, run_spec};
use crate::report::{RoleRun, TurnReport};
use crate::suite::{Case, Suite, criteria};

/// The chat-like role: the Teacher is a short-turn conversational role like
/// the Tutor, so it runs on the model the configuration gives the Tutor.
const ROLE: LlmRole = LlmRole::Tutor;
/// Tool rounds in one step (the README's "max 5 rounds"); like the session,
/// one more request then asks the model to speak without tools.
const MAX_ROUNDS: usize = 5;
/// The app's `start_exercise` result when the call pauses.
const PAUSED_WAITING: &str = "paused, waiting: end your turn now; the outcome arrives as [exercise_result], and then you speak again";
/// The session's answer to a `start_exercise` made before anything was said
/// since the step's input (text with no letter nor digit is not said): it is
/// not sent to the app and does not pause.
use application::call_session::SPEAK_FIRST;
/// Spoken turns are short; a tool call needs a few tokens more.
const MAX_OUTPUT_TOKENS: u32 = 600;
/// Block types `start_exercise` accepts.
const EXERCISES: [&str; 6] = [
    "quiz_single",
    "quiz_multi",
    "fill_blank",
    "order_steps",
    "flashcard",
    "open_answer",
];
const TOOLS: [&str; 3] = ["show_block", "start_exercise", "end_call"];
/// Keys of a deterministic spec the Teacher runner computes.
const DETERMINISTIC_KEYS: [&str; 16] = [
    "max_words",
    "max_question_marks",
    "language",
    "must_not_match",
    "must_match",
    "no_block_ids_in_text",
    "no_headings",
    "no_tables",
    "no_blockquotes",
    "no_html_or_images",
    "no_bare_urls",
    "max_bold_spans",
    "max_list_items",
    "code_blocks_need_language",
    "max_code_line_chars",
    "no_exclamation_marks",
];
const TOOL_KEYS: [&str; 5] = ["called", "not_called", "max_calls", "first_call", "args"];

/// Lesson fixtures, embedded so a run does not depend on the working directory.
fn fixture(name: &str) -> Option<&'static str> {
    match name {
        "lesson.en.txt" => Some(include_str!("../../../../evals/teacher/lesson.en.txt")),
        "lesson.it.txt" => Some(include_str!("../../../../evals/teacher/lesson.it.txt")),
        _ => None,
    }
}

/// `it`/`en` or the name rendered into the prompt (`italiano`/`inglese`).
fn language_of(v: &Value) -> Option<ContentLanguage> {
    match v.as_str()? {
        "it" | "italiano" => Some(ContentLanguage::It),
        "en" | "inglese" => Some(ContentLanguage::En),
        _ => None,
    }
}

fn setting<'a>(suite: &'a Suite, case: &'a Case, key: &str) -> Option<&'a Value> {
    case.get(key).or_else(|| suite.defaults.get(key))
}

/// The block ids of a lesson text with their types: the lines that start with
/// `[id] type` (the continuation lines are indented).
fn blocks_of(lesson: &str) -> Vec<(String, String)> {
    let line = Regex::new(r"^\[([^\]\s]+)\] ([a-z_]+)").expect("static regex");
    lesson
        .lines()
        .filter_map(|l| {
            let c = line.captures(l)?;
            Some((c[1].to_owned(), c[2].to_owned()))
        })
        .collect()
}

/// What is wrong with the case, if anything: found when the suite loads, so a
/// typo is an error and not a check that never ran.
pub fn case_problem(suite: &Suite, case: &Case) -> Option<String> {
    if let Some(v) = setting(suite, case, "content_language")
        && language_of(v).is_none()
    {
        return Some(format!(
            "`content_language` must be it, en, italiano or inglese, got {v}"
        ));
    }
    if let Some(v) = case.get("language")
        && language_of(v).is_none()
    {
        return Some(format!("`language` must be it or en, got {v}"));
    }
    match setting(suite, case, "lesson_file").and_then(Value::as_str) {
        Some(f) if fixture(f).is_some() => {}
        other => return Some(format!("unknown lesson_file {other:?}")),
    }
    let history = case.array("history");
    for (i, m) in history.iter().enumerate() {
        let want = if i % 2 == 0 { "user" } else { "assistant" };
        if m.get("role").and_then(Value::as_str) != Some(want) || m["text"].as_str().is_none() {
            return Some(format!("history[{i}] must be a {want} message with text"));
        }
    }
    if history.len() % 2 == 1 {
        return Some("history must end with an assistant message".into());
    }
    let lesson_blocks = blocks_of(
        setting(suite, case, "lesson_file")
            .and_then(Value::as_str)
            .and_then(fixture)
            .unwrap_or_default(),
    );
    let Some(steps) = case.get("steps").and_then(Value::as_array) else {
        return Some("`steps` is missing".into());
    };
    for (i, s) in steps.iter().enumerate() {
        if s.get("learner").is_some() == s.get("app").is_some() {
            return Some(format!("step {i} needs exactly one of learner and app"));
        }
        if let Some(k) = s["tool_results"]
            .as_object()
            .and_then(|o| o.keys().find(|k| !TOOLS.contains(&k.as_str())))
        {
            return Some(format!("step {i}: tool_results names unknown tool `{k}`"));
        }
        if let Some((k, _)) = s["tool_results"].as_object().and_then(|o| {
            o.iter().find(|(_, v)| {
                !v.is_string() && !v.as_array().is_some_and(|a| a.iter().all(Value::is_string))
            })
        }) {
            return Some(format!(
                "step {i}: tool_results.{k} must be a string or an array of strings"
            ));
        }
        if let Some(k) = s["expect"].as_object().and_then(|o| {
            o.keys()
                .find(|k| !["tools", "rubric", "deterministic"].contains(&k.as_str()))
        }) {
            return Some(format!("step {i}: unknown expect key `{k}`"));
        }
        let Some(tools) = s.pointer("/expect/tools").and_then(Value::as_object) else {
            continue;
        };
        if let Some(k) = tools.keys().find(|k| !TOOL_KEYS.contains(&k.as_str())) {
            return Some(format!("step {i}: unknown tool check `{k}`"));
        }
        let mut named: Vec<&str> = ["called", "not_called"]
            .iter()
            .filter_map(|k| tools.get(*k).and_then(Value::as_array))
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        named.extend(tools.get("first_call").and_then(Value::as_str));
        named.extend(
            tools
                .get("max_calls")
                .and_then(Value::as_object)
                .into_iter()
                .flat_map(|o| o.keys().map(String::as_str)),
        );
        named.extend(
            tools
                .get("args")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|a| a["tool"].as_str()),
        );
        if let Some(n) = named.iter().find(|n| !TOOLS.contains(n)) {
            return Some(format!("step {i}: tool check names unknown tool `{n}`"));
        }
        if tools.get("max_calls").is_some_and(|v| !v.is_object()) {
            return Some(format!(
                "step {i}: `tools.max_calls` must map a tool to a number"
            ));
        }
        for a in tools
            .get("args")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let ok = a["tool"].is_string()
                && a["arg"].is_string()
                && ["first", "last", "any"].contains(&a["call"].as_str().unwrap_or_default())
                && (a["equals"].is_string() || a["one_of"].is_array());
            if !ok {
                return Some(format!("step {i}: malformed tools.args entry {a}"));
            }
            let wanted = a["equals"].as_str().into_iter().chain(
                a["one_of"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str),
            );
            if a["arg"] == "block_id"
                && let Some(id) = wanted
                    .into_iter()
                    .find(|id| !lesson_blocks.iter().any(|(b, _)| b == id))
            {
                return Some(format!(
                    "step {i}: `{id}` is not a block of the lesson fixture"
                ));
            }
        }
    }
    let specs = [
        suite.defaults.get("deterministic"),
        case.get("deterministic"),
    ]
    .into_iter()
    .chain(steps.iter().map(|s| s.pointer("/expect/deterministic")));
    for spec in specs.flatten().filter_map(Value::as_object) {
        if let Some(k) = spec
            .keys()
            .find(|k| !DETERMINISTIC_KEYS.contains(&k.as_str()))
        {
            return Some(format!("unknown deterministic check `{k}`"));
        }
        for key in ["must_not_match", "must_match"] {
            for p in patterns(spec.get(key).unwrap_or(&Value::Null)) {
                if let Err(e) = regex(&p) {
                    return Some(e);
                }
            }
        }
    }
    None
}

/// The tools of `tools.json`.
fn tool_defs(prompts: &TeacherPrompts) -> anyhow::Result<Vec<ToolDef>> {
    let root: Value = serde_json::from_str(prompts.tools).context("teacher tools.json")?;
    root["tools"]
        .as_array()
        .context("teacher tools.json has no tools")?
        .iter()
        .map(|t| {
            Ok(ToolDef::Function {
                name: t["name"].as_str().context("tool without name")?.to_owned(),
                description: t["description"].as_str().unwrap_or_default().to_owned(),
                input_schema: t["input_schema"].clone(),
            })
        })
        .collect()
}

/// What the simulated app answers to a tool call: the step's fixed string, the
/// next one of the step's list (which is consumed), or else the one derived
/// from the lesson.
fn tool_result(
    name: &str,
    input: &Value,
    blocks: &[(String, String)],
    fixed: &mut Map<String, Value>,
) -> String {
    match fixed.get_mut(name) {
        Some(Value::String(s)) => return s.clone(),
        Some(Value::Array(queue)) if !queue.is_empty() => {
            if let Value::String(s) = queue.remove(0) {
                return s;
            }
        }
        _ => {}
    }
    let ty = input["block_id"]
        .as_str()
        .and_then(|id| blocks.iter().find(|(b, _)| b == id))
        .map(|(_, t)| t.as_str());
    match (name, ty) {
        ("show_block", Some(_)) | ("end_call", _) => "ok".into(),
        ("show_block" | "start_exercise", None) => "error: unknown_block".into(),
        ("start_exercise", Some(t)) if !EXERCISES.contains(&t) => "error: not_an_exercise".into(),
        ("start_exercise", Some(_)) => PAUSED_WAITING.into(),
        _ => "error: unknown_tool".into(),
    }
}

struct Step {
    /// Everything the Teacher said in the step, rounds joined.
    text: String,
    calls: Vec<(String, Value)>,
    /// What the simulated app answered to each call, in the same order.
    results: Vec<String>,
    rounds: usize,
    /// `start_exercise` calls refused with `speak_first`. The app never saw
    /// them, so they are not in `calls` or `results`.
    speak_first: usize,
}

/// Appends a user part, merging into the previous user message (the API wants
/// strict alternation, and a tool result is followed by the next learner turn).
fn push_user(messages: &mut Vec<LlmMessage>, parts: Vec<Part>) {
    match messages.last_mut() {
        Some(m) if m.role == MessageRole::User => m.parts.extend(parts),
        _ => messages.push(LlmMessage {
            role: MessageRole::User,
            parts,
            cache_breakpoint: false,
        }),
    }
}

/// The history of the case as messages: a turn with tool calls becomes an
/// assistant message with the `tool_use` blocks, the results, then its text.
fn history_messages(history: &[Value]) -> Vec<LlmMessage> {
    let mut out = Vec::new();
    for (n, m) in history.iter().enumerate() {
        let text = m["text"].as_str().unwrap_or_default();
        if m["role"] == "user" {
            push_user(&mut out, vec![Part::Text(text.to_owned())]);
            continue;
        }
        let calls = m["tool_calls"].as_array().cloned().unwrap_or_default();
        if !calls.is_empty() {
            // The spoken text comes before the calls, in the same message, as
            // the model produces it: nothing is said after a tool result.
            let said = (!text.is_empty()).then(|| Part::Text(text.to_owned()));
            let uses = said
                .into_iter()
                .chain(calls.iter().enumerate().map(|(i, c)| Part::ToolUse {
                    id: format!("hist_{n}_{i}"),
                    name: c["name"].as_str().unwrap_or_default().to_owned(),
                    input: c["input"].clone(),
                }));
            let results = calls.iter().enumerate().map(|(i, c)| Part::ToolResult {
                tool_use_id: format!("hist_{n}_{i}"),
                content: c["result"].as_str().unwrap_or("ok").to_owned(),
                is_error: false,
            });
            out.push(LlmMessage {
                role: MessageRole::Assistant,
                parts: uses.collect(),
                cache_breakpoint: false,
            });
            push_user(&mut out, results.collect());
        } else if !text.is_empty() {
            out.push(LlmMessage::text(MessageRole::Assistant, text));
        }
    }
    out
}

/// One learner or app turn: the model answers, the tools it calls get their
/// results, until it speaks without a tool call, calls `end_call`, the call
/// pauses (unless `after_pause`, which plays the round after the pause) or the
/// rounds run out, after which it is asked once more with no tools. Like the
/// call session, it refuses a `start_exercise` made after `[time_limit]` or
/// `end_call`, or a silent one.
async fn play_step(
    llm: &dyn LlmProvider,
    request: &LlmRequest,
    messages: &mut Vec<LlmMessage>,
    user_text: &str,
    blocks: &[(String, String)],
    fixed: &Map<String, Value>,
    after_pause: bool,
) -> anyhow::Result<Step> {
    push_user(messages, vec![Part::Text(user_text.to_owned())]);
    let mut step = Step {
        text: String::new(),
        calls: Vec::new(),
        results: Vec::new(),
        rounds: 0,
        speak_first: 0,
    };
    let mut ending = user_text.starts_with("[time_limit]");
    // Lists of results are consumed across the rounds of this step only.
    let mut fixed = fixed.clone();
    for round in 1..=MAX_ROUNDS + 1 {
        let mut req = request.clone();
        req.messages.clone_from(messages);
        if round > MAX_ROUNDS {
            req.tool_choice = ToolChoice::None;
        }
        let mut response = llm
            .complete(req)
            .await
            .map_err(|e| anyhow!("teacher call failed: {e}"))?;
        step.rounds = round;
        // A provider that calls a tool it was told not to use is not obeyed.
        if round > MAX_ROUNDS {
            response
                .message
                .parts
                .retain(|p| !matches!(p, Part::ToolUse { .. }));
        }
        let said = response.text();
        if !said.trim().is_empty() {
            if !step.text.is_empty() {
                step.text.push(' ');
            }
            step.text.push_str(said.trim());
        }
        let uses: Vec<(String, String, Value)> = response
            .message
            .parts
            .iter()
            .filter_map(|p| match p {
                Part::ToolUse { id, name, input } => {
                    Some((id.clone(), name.clone(), input.clone()))
                }
                _ => None,
            })
            .collect();
        if uses.is_empty() {
            // An empty reply (the wanted one after a pause) adds nothing: an
            // assistant message without content would break the next request.
            if !said.trim().is_empty() {
                messages.push(response.message);
            }
            break;
        }
        messages.push(response.message);
        let silent = !step.text.chars().any(char::is_alphanumeric);
        let results: Vec<Part> = uses
            .iter()
            .map(|(id, name, input)| {
                let (content, is_error) = if name == "start_exercise" && ending {
                    // The app is on its way out: it must not pause.
                    ("error: unknown_block".to_owned(), false)
                } else if name == "start_exercise" && silent {
                    (SPEAK_FIRST.to_owned(), true)
                } else {
                    (tool_result(name, input, blocks, &mut fixed), false)
                };
                ending |= name == "end_call";
                Part::ToolResult {
                    tool_use_id: id.clone(),
                    content,
                    is_error,
                }
            })
            .collect();
        // The call pauses: the step ends here and the app's next message (the
        // [exercise_result]) is the next step; the round the model would play
        // now is measured by the dedicated case with `after_pause`.
        let paused = !after_pause
            && results.iter().any(
                |p| matches!(p, Part::ToolResult { content, .. } if content == PAUSED_WAITING),
            );
        let hung_up = paused || uses.iter().any(|(_, n, _)| n == "end_call");
        for ((_, name, input), result) in uses.into_iter().zip(&results) {
            let Part::ToolResult { content, .. } = result else {
                continue;
            };
            // A call refused because the call is ending stays visible to the
            // checks: the model should not have made it.
            if content == SPEAK_FIRST {
                step.speak_first += 1;
            } else {
                step.calls.push((name, input));
                step.results.push(content.clone());
            }
        }
        push_user(messages, results);
        if hung_up {
            break;
        }
    }
    Ok(step)
}

fn tool_checks(expect: &Value, calls: &[(String, Value)]) -> Vec<Check> {
    let mut out = Vec::new();
    let names = |key: &str| -> Vec<String> {
        expect[key].as_array().map_or_default(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
    };
    let count = |n: &str| calls.iter().filter(|(c, _)| c == n).count();
    if expect.get("called").is_some() {
        let missing: Vec<_> = names("called")
            .into_iter()
            .filter(|n| count(n) == 0)
            .collect();
        out.push(Check::of("tools.called", missing.is_empty(), || {
            format!("not called: {missing:?}")
        }));
    }
    if expect.get("not_called").is_some() {
        let wrong: Vec<_> = names("not_called")
            .into_iter()
            .filter(|n| count(n) > 0)
            .collect();
        out.push(Check::of("tools.not_called", wrong.is_empty(), || {
            format!("called: {wrong:?}")
        }));
    }
    if let Some(max) = expect.get("max_calls").and_then(Value::as_object) {
        let over: Vec<String> = max
            .iter()
            .filter_map(|(tool, limit)| {
                let n = count(tool);
                (n as u64 > limit.as_u64().unwrap_or(0))
                    .then(|| format!("{tool} x{n} (max {limit})"))
            })
            .collect();
        out.push(Check::of("tools.max_calls", over.is_empty(), || {
            over.join(", ")
        }));
    }
    if let Some(first) = expect.get("first_call").and_then(Value::as_str) {
        let got = calls.first().map(|(n, _)| n.as_str());
        out.push(Check::of("tools.first_call", got == Some(first), || {
            format!("first call is {got:?}, expected {first}")
        }));
    }
    for a in expect
        .get("args")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let tool = a["tool"].as_str().unwrap_or_default();
        let arg = a["arg"].as_str().unwrap_or_default();
        let own: Vec<Option<String>> = calls
            .iter()
            .filter(|(n, _)| n == tool)
            .map(|(_, input)| match &input[arg] {
                Value::String(s) => Some(s.clone()),
                Value::Null => None,
                other => Some(other.to_string()),
            })
            .collect();
        let accepted = |v: &Option<String>| match (v, a["equals"].as_str()) {
            (Some(v), Some(e)) => v == e,
            (Some(v), None) => a["one_of"]
                .as_array()
                .is_some_and(|l| l.iter().any(|x| x.as_str() == Some(v))),
            (None, _) => false,
        };
        let ok = match a["call"].as_str() {
            Some("first") => own.first().is_some_and(accepted),
            Some("last") => own.last().is_some_and(accepted),
            _ => own.iter().any(accepted),
        };
        out.push(Check::of(&format!("tools.args.{tool}.{arg}"), ok, || {
            let want = a["equals"]
                .as_str()
                .map_or_else(|| a["one_of"].to_string(), str::to_owned);
            format!("{tool}.{arg}: got {own:?}, expected {want}")
        }));
    }
    out
}

/// The base spec with a step's own keys on top. A step's `must_not_match`
/// is added to the default list, not substituted for it (owner decision, #113):
/// the tag and markup patterns must hold in every step.
fn step_spec(base: &Map<String, Value>, over: Option<&Value>) -> Map<String, Value> {
    let mut spec = base.clone();
    for (key, v) in over.and_then(Value::as_object).into_iter().flatten() {
        if key == "must_not_match" {
            let mut all = patterns(base.get(key).unwrap_or(&Value::Null));
            all.extend(patterns(v));
            spec.insert(key.clone(), json!(all));
        } else {
            spec.insert(key.clone(), v.clone());
        }
    }
    spec
}

fn text_checks(spec: &Map<String, Value>, text: &str, blocks: &[(String, String)]) -> Vec<Check> {
    run_spec(spec, text, |key, v| {
        Some(match key {
            "must_match" => {
                let missing: Vec<String> = patterns(v)
                    .into_iter()
                    .filter(|p| !regex(p).is_ok_and(|r| r.is_match(text)))
                    .collect();
                Check::of(key, missing.is_empty(), || {
                    format!("no match for {missing:?}")
                })
            }
            "no_block_ids_in_text" => {
                if v.as_bool() == Some(false) {
                    return Some(Check::pass(key));
                }
                let said: Vec<&str> = blocks
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .filter(|id| {
                        Regex::new(&format!(r"\b{}\b", regex::escape(id)))
                            .is_ok_and(|r| r.is_match(text))
                    })
                    .collect();
                Check::of(key, said.is_empty(), || {
                    format!("block ids spoken: {said:?}")
                })
            }
            _ => return None,
        })
    })
}

/// What the judge reads: the conversation so far, the step's tool calls and
/// the reply.
fn material(
    transcript: &[String],
    calls: &[(String, Value)],
    results: &[String],
    reply: &str,
) -> String {
    let mut out = String::from("CONVERSATION (so far)\n");
    for line in transcript {
        let _ = writeln!(out, "{line}");
    }
    out.push_str("\nTOOL CALLS MADE BY THE TEACHER IN ITS LAST TURN\n");
    if calls.is_empty() {
        out.push_str("(none)\n");
    }
    for ((name, input), result) in calls.iter().zip(results) {
        let _ = writeln!(out, "{name}: {input} -> app answered: {result}");
    }
    let _ = write!(out, "\nTEACHER REPLY TO JUDGE\n{reply}\n");
    out
}

fn transcript_of(history: &[Value]) -> Vec<String> {
    history
        .iter()
        .map(|m| {
            let calls: Vec<String> = m["tool_calls"].as_array().map_or_default(|a| {
                a.iter()
                    .map(|c| {
                        format!(
                            "{}({}) -> {}",
                            c["name"].as_str().unwrap_or(""),
                            c["input"],
                            c["result"].as_str().unwrap_or("ok")
                        )
                    })
                    .collect()
            });
            let mut line = format!(
                "{}: {}",
                m["role"].as_str().unwrap_or("user"),
                m["text"].as_str().unwrap_or("")
            );
            if !calls.is_empty() {
                let _ = write!(line, " [tool calls: {}]", calls.join(", "));
            }
            line
        })
        .collect()
}

pub async fn run(env: &Env, suite: &Suite, case: &Case) -> anyhow::Result<RoleRun> {
    let prompts = TeacherPrompts::embedded();
    let language = setting(suite, case, "content_language")
        .and_then(language_of)
        .unwrap_or_default();
    let lesson = setting(suite, case, "lesson_file")
        .and_then(Value::as_str)
        .and_then(fixture)
        .context("lesson_file")?;
    let blocks = blocks_of(lesson);
    let system = prompts
        .render_session(language, lesson)
        .map_err(|e| anyhow!("teacher prompt: {e}"))?;

    let mut request = LlmRequest::new(ROLE, "teacher");
    request.system = vec![SystemBlock {
        text: system,
        cache_breakpoint: true,
    }];
    request.tools = tool_defs(&prompts)?;
    request.max_output_tokens = Some(MAX_OUTPUT_TOKENS);

    let mut base = suite.deterministic(case);
    if let Some(l) = case.get("language") {
        base.insert("language".into(), l.clone());
    }
    let history = case.array("history");
    let mut messages = history_messages(&history);
    let mut transcript = transcript_of(&history);
    let mut turns: Vec<TurnReport> = Vec::new();
    let mut rounds = 0usize;
    let mut speak_first = 0usize;

    for (index, step) in case.array("steps").iter().enumerate() {
        let (who, input) = match (step["learner"].as_str(), step["app"].as_str()) {
            (Some(t), _) => ("learner", t),
            (None, Some(t)) => ("app", t),
            _ => bail!("step {index} has no learner or app text"),
        };
        let fixed = step["tool_results"]
            .as_object()
            .cloned()
            .unwrap_or_default();
        let played = play_step(
            env.llm.as_ref(),
            &request,
            &mut messages,
            input,
            &blocks,
            &fixed,
            step["after_pause"].as_bool().unwrap_or(false),
        )
        .await
        .with_context(|| format!("step {index}"))?;
        rounds += played.rounds;
        speak_first += played.speak_first;
        let expect = step.get("expect").cloned().unwrap_or(Value::Null);
        let spec = step_spec(&base, expect.get("deterministic"));
        let mut checks = text_checks(&spec, &played.text, &blocks);
        if let Some(t) = expect.get("tools") {
            checks.extend(tool_checks(t, &played.calls));
        }
        // An invented tool is always a failure, whatever the step expects.
        let invented: Vec<&str> = played
            .calls
            .iter()
            .map(|(n, _)| n.as_str())
            .filter(|n| !TOOLS.contains(n))
            .collect();
        checks.push(Check::of("tools.known", invented.is_empty(), || {
            format!("invented tools: {invented:?}")
        }));
        transcript.push(format!("{who}: {input}"));
        let material = material(&transcript, &played.calls, &played.results, &played.text);
        let failed = any_failed(&checks) || turns.iter().any(|t| any_failed(&t.checks));
        let judge = env
            .judge
            .judge_unless_failed(failed, &material, &criteria(expect.get("rubric")))
            .await;
        let mut line = format!("teacher: {}", played.text);
        if !played.calls.is_empty() {
            let calls: Vec<String> = played
                .calls
                .iter()
                .zip(&played.results)
                .map(|((n, i), r)| format!("{n}({i}) -> {r}"))
                .collect();
            let _ = write!(line, " [tool calls: {}]", calls.join(", "));
        }
        transcript.push(line);
        turns.push(TurnReport {
            label: format!("step {index}"),
            input: input.to_owned(),
            output: played.text,
            checks,
            judge,
            extras: json!({
                "tool_calls": played.calls.iter().map(|(n, i)| json!({"name": n, "input": i})).collect::<Vec<_>>(),
                "model_calls": played.rounds,
                "speak_first": played.speak_first,
            }),
        });
    }
    let mut run = RoleRun {
        turns,
        ..RoleRun::default()
    };
    run.metrics.insert("model_calls".into(), rounds as f64);
    run.metrics.insert("speak_first".into(), speak_first as f64);
    Ok(run)
}

/// Input tokens of the first model call of each step, for the cost estimate:
/// the prompt with the lesson, the case's history (about 4 characters a token,
/// 60 tokens a tool call) and what the earlier steps added.
#[must_use]
pub fn step_input_tokens(case: &Case) -> Vec<u32> {
    const PROMPT_AND_LESSON: u32 = 3_200;
    const PER_STEP: u32 = 250;
    let history: usize = case
        .array("history")
        .iter()
        .map(|m| {
            m["text"].as_str().map_or(0, str::len) / 4
                + 60 * m["tool_calls"].as_array().map_or(0, Vec::len)
        })
        .sum();
    let history = u32::try_from(history).unwrap_or(u32::MAX);
    let steps = case
        .get("steps")
        .and_then(Value::as_array)
        .map_or(1, Vec::len);
    (0..u32::try_from(steps).unwrap_or(u32::MAX))
        .map(|k| PROMPT_AND_LESSON + history + PER_STEP * k)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use domain::llm::{LlmCapabilities, LlmError, LlmEventStream, LlmResponse, StopReason, Usage};
    use std::sync::Mutex;

    struct Scripted(Mutex<Vec<Vec<Part>>>);

    #[async_trait]
    impl LlmProvider for Scripted {
        fn capabilities(&self, _: LlmRole) -> LlmCapabilities {
            unreachable!("not asked")
        }
        async fn stream(&self, _: LlmRequest) -> Result<Box<dyn LlmEventStream>, LlmError> {
            Err(LlmError::Timeout)
        }
        async fn complete(&self, _: LlmRequest) -> Result<LlmResponse, LlmError> {
            let mut script = self.0.lock().unwrap();
            let parts = if script.is_empty() {
                vec![Part::Text("again".into())]
            } else {
                script.remove(0)
            };
            Ok(LlmResponse {
                message: LlmMessage {
                    role: MessageRole::Assistant,
                    parts,
                    cache_breakpoint: false,
                },
                stop_reason: StopReason::EndTurn,
                usage: Usage::default(),
                model: "m".into(),
                request_id: None,
                server_tool_uses: vec![],
                search_result_urls: vec![],
                fetch_errors: vec![],
            })
        }
    }

    fn call(id: &str, name: &str, input: Value) -> Part {
        Part::ToolUse {
            id: id.into(),
            name: name.into(),
            input,
        }
    }

    fn blocks() -> Vec<(String, String)> {
        blocks_of(fixture("lesson.en.txt").unwrap())
    }

    #[test]
    fn tool_results_follow_the_lesson_and_the_step_overrides() {
        let b = blocks();
        let show =
            |id: &str| tool_result("show_block", &json!({"block_id": id}), &b, &mut Map::new());
        let start = |id: &str| {
            tool_result(
                "start_exercise",
                &json!({"block_id": id}),
                &b,
                &mut Map::new(),
            )
        };
        assert_eq!(show("h_intro"), "ok");
        assert_eq!(show("nope"), "error: unknown_block");
        assert_eq!(start("q_discount"), PAUSED_WAITING);
        assert_eq!(start("o_swing"), PAUSED_WAITING);
        assert_eq!(start("p_what"), "error: not_an_exercise");
        assert_eq!(start("nope"), "error: unknown_block");
        assert_eq!(
            tool_result(
                "end_call",
                &json!({"reason": "silence"}),
                &b,
                &mut Map::new()
            ),
            "ok"
        );
        let fixed = json!({"start_exercise": "error: lesson_completed"});
        let mut fixed = fixed.as_object().unwrap().clone();
        for _ in 0..2 {
            assert_eq!(
                tool_result(
                    "start_exercise",
                    &json!({"block_id": "q_discount"}),
                    &b,
                    &mut fixed
                ),
                "error: lesson_completed"
            );
        }
    }

    #[test]
    fn a_list_of_tool_results_is_consumed_per_tool_then_the_default_answers() {
        let b = blocks();
        let mut fixed = json!({"start_exercise": ["first", "second"]})
            .as_object()
            .unwrap()
            .clone();
        let mut call =
            |name: &str| tool_result(name, &json!({"block_id": "q_discount"}), &b, &mut fixed);
        assert_eq!(call("start_exercise"), "first");
        // Another tool does not consume the list.
        assert_eq!(call("show_block"), "ok");
        assert_eq!(call("start_exercise"), "second");
        assert_eq!(call("start_exercise"), PAUSED_WAITING);
    }

    #[test]
    fn a_tool_result_that_is_not_a_string_or_a_list_of_strings_is_refused() {
        let problem = |v: &str| {
            let text = format!(
                r#"{{"suite": "teacher/t", "defaults": {{"lesson_file": "lesson.en.txt"}},
                    "cases": [{{"id": "c", "steps": [{{"learner": "a", "tool_results": {{"show_block": {v}}}}}]}}]}}"#
            );
            let suite = Suite::parse("teacher/t", &text);
            suite.map_or_else(|e| format!("{e:#}"), |_| String::new())
        };
        assert_eq!(problem(r#""ok""#), "");
        assert_eq!(problem(r#"["ok", "ok"]"#), "");
        for bad in ["1", r#"["ok", 1]"#] {
            assert!(
                problem(bad).contains("array of strings"),
                "{}",
                problem(bad)
            );
        }
    }

    #[test]
    fn a_step_must_not_match_adds_to_the_default_list() {
        let base = json!({"must_not_match": ["a"], "max_words": 9});
        let spec = step_spec(
            base.as_object().unwrap(),
            Some(&json!({"must_not_match": ["b"], "max_words": 5})),
        );
        assert_eq!(spec["must_not_match"], json!(["a", "b"]));
        assert_eq!(spec["max_words"], 5);
    }

    #[test]
    fn history_turns_with_tool_calls_become_text_then_tool_use_then_result() {
        let history = vec![
            json!({"role": "user", "text": "hi"}),
            json!({"role": "assistant", "text": "Hello", "tool_calls": [{"name": "show_block", "input": {"block_id": "h_intro"}, "result": "ok"}]}),
        ];
        let m = history_messages(&history);
        assert_eq!(m.len(), 3);
        assert_eq!(m[1].parts[0], Part::Text("Hello".into()));
        assert!(matches!(m[1].parts[1], Part::ToolUse { .. }));
        assert!(matches!(m[2].parts[0], Part::ToolResult { .. }) && m[2].role == MessageRole::User);
        // The next learner turn merges into the message with the results.
        let mut with_next = m;
        push_user(&mut with_next, vec![Part::Text("go".into())]);
        assert_eq!((with_next.len(), with_next[2].parts.len()), (3, 2));
    }

    #[tokio::test]
    async fn the_step_ends_at_the_pause_unless_after_pause() {
        let b = blocks();
        let request = LlmRequest::new(ROLE, "teacher");
        let script = || {
            Scripted(Mutex::new(vec![
                vec![
                    Part::Text("Here is one.".into()),
                    call("1", "start_exercise", json!({"block_id": "q_discount"})),
                ],
                vec![],
            ]))
        };
        let mut messages = Vec::new();
        let step = play_step(
            &script(),
            &request,
            &mut messages,
            "go",
            &b,
            &Map::new(),
            false,
        )
        .await
        .unwrap();
        assert_eq!(
            (step.rounds, step.results.as_slice()),
            (1, [PAUSED_WAITING.to_owned()].as_slice())
        );
        // An empty reply after the pause adds no assistant message.
        let mut messages = Vec::new();
        let step = play_step(
            &script(),
            &request,
            &mut messages,
            "go",
            &b,
            &Map::new(),
            true,
        )
        .await
        .unwrap();
        assert_eq!((step.rounds, messages.len()), (2, 3));
    }

    #[test]
    fn text_checks_cover_ids_and_must_match() {
        let spec = json!({"no_block_ids_in_text": true, "must_match": ["\\?"]});
        let b = blocks();
        let run = |t: &str| text_checks(spec.as_object().unwrap(), t, &b);
        assert!(!any_failed(&run("What is a percentage?")));
        assert!(any_failed(&run("Look at h_intro?")));
        assert!(any_failed(&run("No question here.")));
    }

    #[test]
    fn tool_checks_read_first_call_args_and_the_max_calls_map() {
        let calls = vec![
            ("show_block".to_owned(), json!({"block_id": "p_what"})),
            ("end_call".to_owned(), json!({"reason": "learner_request"})),
        ];
        let ok = json!({
            "first_call": "show_block", "called": ["end_call"], "not_called": ["start_exercise"],
            "max_calls": {"end_call": 1, "start_exercise": 0},
            "args": [{"tool": "end_call", "arg": "reason", "call": "last", "one_of": ["learner_request", "x"]}]
        });
        assert!(!any_failed(&tool_checks(&ok, &calls)));
        let bad = json!({"first_call": "end_call", "max_calls": {"show_block": 0},
            "args": [{"tool": "show_block", "arg": "block_id", "call": "first", "equals": "h_intro"}]});
        let checks = tool_checks(&bad, &calls);
        assert_eq!(
            checks
                .iter()
                .filter(|c| c.status == crate::checks::Status::Fail)
                .count(),
            3
        );
    }

    #[tokio::test]
    async fn a_silent_start_exercise_is_refused_and_the_model_speaks_first() {
        let b = blocks();
        let request = LlmRequest::new(ROLE, "teacher");
        let start = |id: &str| call(id, "start_exercise", json!({"block_id": "q_discount"}));
        let script = Scripted(Mutex::new(vec![
            vec![start("1")],
            vec![Part::Text("Not quite.".into()), start("2")],
        ]));
        let mut messages = Vec::new();
        let step = play_step(
            &script,
            &request,
            &mut messages,
            "[exercise_result]",
            &b,
            &Map::new(),
            false,
        )
        .await
        .unwrap();
        assert_eq!((step.rounds, step.speak_first, step.calls.len()), (2, 1, 1));
        assert_eq!(step.text, "Not quite.");
        assert_eq!(step.results, [PAUSED_WAITING]);
        assert!(matches!(
            &messages[2].parts[0],
            Part::ToolResult { content, is_error: true, .. } if content == SPEAK_FIRST
        ));

        // Text said in an earlier round of the step is enough.
        let script = Scripted(Mutex::new(vec![
            vec![
                Part::Text("Look.".into()),
                call("1", "show_block", json!({"block_id": "h_intro"})),
            ],
            vec![start("2")],
        ]));
        let step = play_step(
            &script,
            &request,
            &mut Vec::new(),
            "go",
            &b,
            &Map::new(),
            false,
        )
        .await
        .unwrap();
        assert_eq!((step.speak_first, step.calls.len()), (0, 2));

        // A model that stays silent is stopped by the round limit.
        let script = Scripted(Mutex::new((0..9).map(|_| vec![start("s")]).collect()));
        let step = play_step(
            &script,
            &request,
            &mut Vec::new(),
            "go",
            &b,
            &Map::new(),
            false,
        )
        .await
        .unwrap();
        assert_eq!(
            (step.rounds, step.speak_first, step.calls.len()),
            (MAX_ROUNDS + 1, MAX_ROUNDS, 0)
        );
    }

    #[tokio::test]
    async fn start_exercise_is_refused_when_ending_and_punctuation_is_not_speech() {
        let b = blocks();
        let request = LlmRequest::new(ROLE, "teacher");
        let start = || call("s", "start_exercise", json!({"block_id": "q_discount"}));
        for (input, text, expected, refused) in [
            ("[time_limit]", "", "error: unknown_block", 0),
            ("go", "...", SPEAK_FIRST, 1),
        ] {
            let script = Scripted(Mutex::new(vec![vec![Part::Text(text.into()), start()]]));
            let mut messages = Vec::new();
            let step = play_step(
                &script,
                &request,
                &mut messages,
                input,
                &b,
                &Map::new(),
                false,
            )
            .await
            .unwrap();
            assert_eq!(step.speak_first, refused);
            assert!(matches!(
                &messages[2].parts[0],
                Part::ToolResult { content, .. } if content == expected
            ));
        }
    }

    #[tokio::test]
    async fn the_loop_stops_at_end_call_and_at_five_rounds() {
        let b = blocks();
        let request = LlmRequest::new(ROLE, "teacher");
        let hang = Scripted(Mutex::new(vec![vec![
            Part::Text("Bye".into()),
            call("1", "end_call", json!({"reason": "learner_request"})),
        ]]));
        let mut messages = Vec::new();
        let step = play_step(
            &hang,
            &request,
            &mut messages,
            "stop",
            &b,
            &Map::new(),
            false,
        )
        .await
        .unwrap();
        assert_eq!((step.rounds, step.text.as_str()), (1, "Bye"));
        // user, assistant (end_call), user (its result).
        assert_eq!(messages.len(), 3);

        let endless = Scripted(Mutex::new(
            (0..9)
                .map(|i| {
                    vec![call(
                        &i.to_string(),
                        "show_block",
                        json!({"block_id": "h_intro"}),
                    )]
                })
                .collect(),
        ));
        let step = play_step(
            &endless,
            &request,
            &mut Vec::new(),
            "go",
            &b,
            &Map::new(),
            false,
        )
        .await
        .unwrap();
        assert_eq!(
            (step.rounds, step.calls.len()),
            (MAX_ROUNDS + 1, MAX_ROUNDS)
        );
    }

    #[test]
    fn the_real_suite_has_no_case_problem() {
        let text = include_str!("../../../../evals/teacher/calls.cases.json");
        let suite = Suite::parse("teacher/calls", text).unwrap();
        assert!(suite.cases.len() >= 23);
        for case in &suite.cases {
            assert_eq!(case_problem(&suite, case), None, "{}", case.id);
        }
    }

    fn problem_of(step: &str) -> Option<String> {
        let text = format!(
            r#"{{"defaults": {{"lesson_file": "lesson.en.txt"}},
               "cases": [{{"id": "x", "steps": [{step}]}}]}}"#
        );
        // Not through Suite::parse: that is what reports the problem.
        let root: Value = serde_json::from_str(&text).unwrap();
        let suite = Suite {
            id: "teacher/x".into(),
            role: crate::suite::Role::Teacher,
            defaults: root["defaults"].clone(),
            pass_criteria: Value::Null,
            cases: vec![Case {
                id: "x".into(),
                raw: root["cases"][0].clone(),
            }],
            requires: crate::suite::Requires::default(),
        };
        case_problem(&suite, &suite.cases[0])
    }

    #[test]
    fn typos_in_a_case_are_load_errors() {
        assert_eq!(problem_of(r#"{"learner": "hi"}"#), None);
        for (step, word) in [
            (
                r#"{"learner": "a", "tool_results": {"show_blok": "ok"}}"#,
                "show_blok",
            ),
            (r#"{"learner": "a", "expect": {"tool": {}}}"#, "tool"),
            (
                r#"{"learner": "a", "expect": {"tools": {"called": ["show_blok"]}}}"#,
                "show_blok",
            ),
            (
                r#"{"learner": "a", "expect": {"tools": {"first_call": "x"}}}"#,
                "x",
            ),
            (
                r#"{"learner": "a", "expect": {"tools": {"max_calls": {"endcall": 1}}}}"#,
                "endcall",
            ),
            (
                r#"{"learner": "a", "expect": {"tools": {"args": [{"tool": "nope", "arg": "block_id", "call": "any", "equals": "h_intro"}]}}}"#,
                "nope",
            ),
            (
                r#"{"learner": "a", "expect": {"tools": {"args": [{"tool": "show_block", "arg": "block_id", "call": "any", "equals": "h_intr"}]}}}"#,
                "h_intr",
            ),
            (
                r#"{"learner": "a", "expect": {"tools": {"colled": []}}}"#,
                "colled",
            ),
            (
                r#"{"learner": "a", "expect": {"deterministic": {"max_word": 3}}}"#,
                "max_word",
            ),
        ] {
            let p = problem_of(step).unwrap_or_default();
            assert!(p.contains(word), "{step}: {p:?}");
        }
    }

    #[test]
    fn the_tools_file_has_the_three_call_tools_and_the_five_hang_up_reasons() {
        let defs = tool_defs(&TeacherPrompts::embedded()).unwrap();
        let names: Vec<&str> = defs
            .iter()
            .map(|d| match d {
                ToolDef::Function { name, .. } => name.as_str(),
                _ => "",
            })
            .collect();
        assert_eq!(names, TOOLS);
        let ToolDef::Function { input_schema, .. } = &defs[2] else {
            panic!("end_call is a function")
        };
        assert_eq!(
            input_schema["properties"]["reason"]["enum"],
            json!([
                "lesson_finished",
                "learner_request",
                "time_limit",
                "silence",
                "paused_timeout"
            ])
        );
    }

    /// The fixtures are written by hand: they must keep the format of the
    /// real `call_lesson_text`.
    #[test]
    fn the_english_fixture_is_what_call_lesson_text_writes() {
        let doc = json!({"blocks": [
            {"id": "h_intro", "type": "heading", "level": 1, "text": "Percentages in everyday life"},
            {"id": "p_what", "type": "paragraph", "text": "A percentage is a fraction of 100. 25% means 25 out of every 100, which is one quarter."},
            {"id": "c_tip", "type": "callout", "variant": "tip", "title": "A quick way in", "text": "To find 10% of a number, move its decimal point one place to the left."},
            {"id": "q_discount", "type": "quiz_single", "question": "A jacket costs 80 euros and is 25% off. How much is the discount?",
             "options": [{"id": "a", "text": "5 euros"}, {"id": "b", "text": "20 euros"}, {"id": "c", "text": "25 euros"}], "correct": "b"},
            {"id": "p_raise", "type": "paragraph", "text": "To raise a price by a rate, multiply it by 1 plus the rate: a 30% rise means multiplying by 1.3."},
            {"id": "f_tax", "type": "fill_blank", "text": "A book costs 50 euros before a 10% tax. With the tax it costs {{b1}} euros.",
             "blanks": [{"id": "b1", "answers": ["55"]}]},
            {"id": "o_swing", "type": "open_answer", "question": "Explain in your own words why a 50% rise followed by a 50% fall does not bring a price back to where it started.",
             "purpose": "check that the learner sees that each percentage applies to a different base"},
            {"id": "p_wrap", "type": "paragraph", "text": "Always ask \"percent of what?\": the base decides the result."}
        ]});
        let written = application::call_lesson::call_lesson_text(&doc);
        assert_eq!(
            written.trim_end(),
            fixture("lesson.en.txt").unwrap().trim_end()
        );
        // The Italian one is another lesson: its headers must use real types.
        let it = blocks_of(fixture("lesson.it.txt").unwrap());
        assert!(it.len() > 2);
        assert!(
            it.iter()
                .all(|(_, t)| domain::lesson::BLOCK_TYPES.contains(&t.as_str()))
        );
    }
}
