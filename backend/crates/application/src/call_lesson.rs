//! The lesson as compact text for the voice call prompt (ADR 0026): every
//! block in order with its id, so the teacher can point at it, and the
//! exercises with their text but never their solutions.
//!
//! Allowlist, not denylist: each block type has the fields it shows listed
//! below, so a field added to the contract later stays out until someone
//! decides it is safe. The client view is not used: it still carries what the
//! app grades locally (correct answers, feedback, the flashcard back).

use domain::lesson::clean_markdown;
use serde_json::Value;

use crate::context::one_line;

/// A `missing_component` holds blocks of other types only (`sdui.md` §4); the
/// guard keeps a malformed document from recursing without end.
const MAX_DEPTH: usize = 2;
const BLANK: &str = "___";

/// One line per block, `[id] type: text`, extra lines indented by two spaces.
/// Pure over the stored document (blocks, glossary, sources).
#[must_use]
pub fn call_lesson_text(document: &Value) -> String {
    let Some(blocks) = document.get("blocks").and_then(Value::as_array) else {
        return String::new();
    };
    blocks
        .iter()
        .flat_map(|b| render(b, document, 0))
        .collect::<Vec<_>>()
        .join("\n")
}

fn render(block: &Value, doc: &Value, depth: usize) -> Vec<String> {
    let id = one_line(text_of(block, "id"));
    let ty = one_line(text_of(block, "type"));
    let id = if id.is_empty() { "?".to_owned() } else { id };
    let (head, extra) = if depth >= MAX_DEPTH {
        (String::new(), Vec::new())
    } else {
        body(&ty, block, doc, depth)
    };
    let mut lines = vec![if head.is_empty() {
        format!("[{id}] {ty}")
    } else {
        format!("[{id}] {ty}: {head}")
    }];
    lines.extend(extra.into_iter().map(|l| format!("  {l}")));
    lines
}

/// The text after the type, and the extra lines (indented by the caller).
#[allow(clippy::too_many_lines)] // one flat table of block types
fn body(ty: &str, b: &Value, doc: &Value, depth: usize) -> (String, Vec<String>) {
    let md = |name: &str| clean_md(doc, text_of(b, name));
    let plain = |name: &str| one_line(text_of(b, name));
    let has = |name: &str| !text_of(b, name).trim().is_empty();
    match ty {
        "heading" => {
            let level = b.get("level").and_then(Value::as_u64).unwrap_or(1);
            (format!("(level {level}) {}", plain("text")), Vec::new())
        }
        "paragraph" => (md("text"), Vec::new()),
        "callout" => {
            let variant = plain("variant");
            let title = plain("title");
            let head = if has("title") {
                format!("({variant}) {title} — {}", md("text"))
            } else {
                format!("({variant}) {}", md("text"))
            };
            (head, Vec::new())
        }
        "code" => {
            let caption = md("caption");
            let head = format!("({}) {caption}", plain("language"));
            (head.trim_end().to_owned(), code_lines(text_of(b, "code")))
        }
        "glossary_term" => {
            let key = text_of(b, "key");
            let entry = items(doc, "glossary")
                .iter()
                .find(|e| text_of(e, "key") == key);
            let head = match entry {
                Some(e) => format!(
                    "{} — {}",
                    one_line(text_of(e, "term")),
                    clean_md(doc, text_of(e, "definition"))
                ),
                None => one_line(key),
            };
            (head, Vec::new())
        }
        "quiz_single" | "quiz_multi" => {
            let mut extra = exercise_code(b);
            // Only the option text: `correct` and the feedback stay out.
            extra.extend(
                items(b, "options")
                    .iter()
                    .map(|o| format!("- {}", clean_md(doc, text_of(o, "text")))),
            );
            (md("question"), extra)
        }
        "fill_blank" => (blank_out(&md("text")), Vec::new()),
        "order_steps" => {
            let stored: Vec<String> = items(b, "steps")
                .iter()
                .map(|s| clean_md(doc, text_of(s, "text")))
                .collect();
            let mut extra = vec!["steps (unordered):".to_owned()];
            extra.extend(shuffled(&stored).into_iter().map(|s| format!("  - {s}")));
            (md("prompt"), extra)
        }
        "flashcard" => (md("front"), exercise_code(b)),
        "open_answer" => {
            let mut extra = exercise_code(b);
            if has("purpose") {
                extra.push(format!("purpose: {}", plain("purpose")));
            }
            (md("question"), extra)
        }
        "checklist" => (
            plain("title"),
            items(b, "items")
                .iter()
                .map(|i| format!("- {}", clean_md(doc, text_of(i, "text"))))
                .collect(),
        ),
        "prediction" => (md("prompt"), Vec::new()),
        "primary_source" => {
            let key = text_of(b, "source");
            let title = items(doc, "sources")
                .iter()
                .find(|s| text_of(s, "key") == key)
                .map_or_else(|| one_line(key), |s| one_line(text_of(s, "title")));
            (format!("{title} — {}", md("why")), Vec::new())
        }
        "lesson_link" => (plain("label"), Vec::new()),
        "ask_agent" => (
            plain("label"),
            vec![format!("prompt hint: {}", plain("prompt_hint"))],
        ),
        "diagram" => (
            plain("title"),
            vec![
                format!("alt: {}", plain("alt")),
                format!("caption: {}", md("caption")),
            ],
        ),
        "missing_component" => (
            md("purpose"),
            items(b, "fallback")
                .iter()
                .flat_map(|f| render(f, doc, depth + 1))
                .collect(),
        ),
        // Unknown type: id and type only, nothing else is known to be safe.
        _ => (String::new(), Vec::new()),
    }
}

fn text_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn items<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn clean_md(doc: &Value, md: &str) -> String {
    one_line(&clean_markdown(doc, md))
}

/// Every `{{blank_id}}` becomes `___`; the blanks' answers are never read.
fn blank_out(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let Some(len) = rest[start + 2..].find("}}") else {
            break;
        };
        out.push_str(&rest[..start]);
        out.push_str(BLANK);
        rest = &rest[start + 2 + len + 2..];
    }
    out.push_str(rest);
    out
}

/// A fixed order that differs from the stored (correct) one: by text, or the
/// stored order reversed when sorting by text gives it back. Steps whose
/// texts are all equal cannot be told apart, so their order reveals nothing.
fn shuffled(stored: &[String]) -> Vec<String> {
    let mut sorted = stored.to_vec();
    sorted.sort();
    if sorted == stored {
        sorted.reverse();
    }
    sorted
}

fn code_lines(code: &str) -> Vec<String> {
    code.lines()
        .map(|l| format!("  {}", l.trim_end()))
        .collect()
}

/// The optional `code` of an exercise (`sdui.md` §4.1), before the question.
fn exercise_code(b: &Value) -> Vec<String> {
    let Some(code) = b.get("code").filter(|c| c.is_object()) else {
        return Vec::new();
    };
    let mut lines = vec![format!("code ({}):", one_line(text_of(code, "language")))];
    lines.extend(code_lines(text_of(code, "code")));
    lines
}
