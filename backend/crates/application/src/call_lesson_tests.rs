//! The call prompt text of a lesson: every block in order, never a solution.

use domain::lesson::BLOCK_TYPES;
use serde_json::{Value, json};

use crate::call_lesson::call_lesson_text;

fn doc(blocks: &Value) -> Value {
    json!({
        "glossary": [{"key": "own", "term": "ownership", "definition": "Who *drops* the value[^b]."}],
        "sources": [{"key": "b", "resource_id": null, "title": "The Book", "url": "https://x.y"}],
        "blocks": blocks
    })
}

fn text(block: &Value) -> String {
    call_lesson_text(&doc(&json!([block])))
}

/// One sample per catalogue type, every solution field holding a sentinel.
fn samples() -> Vec<Value> {
    let options = json!([
        {"id": "a", "text": "Opt A", "feedback": "SENT_FEEDBACK_A"},
        {"id": "SENT_CORRECT_ID", "text": "Opt B", "feedback": "SENT_FEEDBACK_B"},
        {"id": "c", "text": "Opt C", "feedback": "SENT_FEEDBACK_C"}
    ]);
    let code = json!({"language": "rust", "code": "let a = 1;\nlet b = 2;"});
    vec![
        json!({"id": "h", "type": "heading", "level": 2, "text": "Title"}),
        json!({"id": "p", "type": "paragraph", "lang": "SENT_LANG", "text": "See [[own]] and **this**[^b]."}),
        json!({"id": "c", "type": "callout", "variant": "tip", "title": "Note", "text": "Body"}),
        json!({"id": "k", "type": "code", "language": "rust", "caption": "Cap", "code": "fn main() {}\nlet x = 1;", "highlight_lines": [1]}),
        json!({"id": "g", "type": "glossary_term", "key": "own"}),
        json!({"id": "qs", "type": "quiz_single", "skill": "SENT_SKILL", "code": code, "question": "Which?",
            "options": options, "correct": "SENT_CORRECT_ID", "required": true}),
        json!({"id": "qm", "type": "quiz_multi", "question": "Which ones?", "options": options,
            "correct": ["SENT_CORRECT_ID", "a"]}),
        json!({"id": "fb", "type": "fill_blank", "text": "A {{b1}} and {{b2}}.",
            "blanks": [{"id": "b1", "answers": ["SENT_ANSWER_1"]}, {"id": "b2", "answers": ["SENT_ANSWER_2"]}],
            "feedback": {"correct": "SENT_FB_OK", "incorrect": "SENT_FB_KO"}}),
        json!({"id": "os", "type": "order_steps", "prompt": "Order them",
            "steps": [{"id": "s1", "text": "Alpha"}, {"id": "s2", "text": "Beta"}, {"id": "s3", "text": "Gamma"}],
            "feedback": {"correct": "SENT_OS_OK", "incorrect": "SENT_OS_KO"}}),
        json!({"id": "fc", "type": "flashcard", "code": code, "front": "Front?", "back": "SENT_BACK"}),
        json!({"id": "oa", "type": "open_answer", "code": code, "question": "Explain.", "purpose": "practice",
            "difficulty": "hard", "probe": "edge_case", "max_chars": 500,
            "rubric": "SENT_RUBRIC", "rubric_points": ["SENT_POINT_1", "SENT_POINT_2"]}),
        json!({"id": "cl", "type": "checklist", "title": "Done?", "items": [{"id": "i1", "text": "One"}, {"id": "i2", "text": "Two"}]}),
        json!({"id": "pr", "type": "prediction", "prompt": "What happens?"}),
        json!({"id": "ps", "type": "primary_source", "source": "b", "why": "Read it."}),
        json!({"id": "ll", "type": "lesson_link", "lesson_id": "00000000-0000-0000-0000-000000000001", "label": "Next one"}),
        json!({"id": "aa", "type": "ask_agent", "label": "Ask", "prompt_hint": "Why so?"}),
        json!({"id": "dg", "type": "diagram", "layout": "flow", "title": "Flow", "nodes": [], "alt": "Two boxes", "caption": "Look"}),
        json!({"id": "mc", "type": "missing_component", "wanted": "slider", "purpose": "Show it",
            "fallback": [{"id": "in", "type": "paragraph", "text": "Inner"}]}),
    ]
}

#[test]
fn samples_cover_every_block_kind() {
    let covered: Vec<String> = samples()
        .iter()
        .map(|b| b["type"].as_str().unwrap_or_default().to_owned())
        .collect();
    for ty in BLOCK_TYPES {
        assert!(covered.iter().any(|c| c == ty), "no sample for {ty}");
    }
    assert_eq!(
        covered.len(),
        BLOCK_TYPES.len(),
        "sample of an unknown type"
    );
}

#[test]
fn every_block_kind_renders_its_line() {
    let expected = [
        ("h", "[h] heading: (level 2) Title"),
        ("p", "[p] paragraph: See ownership and this."),
        ("c", "[c] callout: (tip) Note — Body"),
        (
            "k",
            "[k] code: (rust) Cap\n    fn main() {}\n    let x = 1;",
        ),
        ("g", "[g] glossary_term: ownership — Who drops the value."),
        (
            "qs",
            "[qs] quiz_single: Which?\n  code (rust):\n    let a = 1;\n    let b = 2;\n  - Opt A\n  - Opt B\n  - Opt C",
        ),
        (
            "qm",
            "[qm] quiz_multi: Which ones?\n  - Opt A\n  - Opt B\n  - Opt C",
        ),
        ("fb", "[fb] fill_blank: A ___ and ___."),
        (
            "os",
            "[os] order_steps: Order them\n  steps (unordered):\n    - Gamma\n    - Beta\n    - Alpha",
        ),
        (
            "fc",
            "[fc] flashcard: Front?\n  code (rust):\n    let a = 1;\n    let b = 2;",
        ),
        (
            "oa",
            "[oa] open_answer: Explain.\n  code (rust):\n    let a = 1;\n    let b = 2;\n  purpose: practice",
        ),
        ("cl", "[cl] checklist: Done?\n  - One\n  - Two"),
        ("pr", "[pr] prediction: What happens?"),
        ("ps", "[ps] primary_source: The Book — Read it."),
        ("ll", "[ll] lesson_link: Next one"),
        ("aa", "[aa] ask_agent: Ask\n  prompt hint: Why so?"),
        (
            "dg",
            "[dg] diagram: Flow\n  alt: Two boxes\n  caption: Look",
        ),
        (
            "mc",
            "[mc] missing_component: Show it\n  [in] paragraph: Inner",
        ),
    ];
    for block in samples() {
        let id = block["id"].as_str().unwrap_or_default().to_owned();
        let want = expected.iter().find(|(i, _)| *i == id).map(|(_, t)| *t);
        assert_eq!(Some(text(&block).as_str()), want, "{id}");
    }
    assert_eq!(expected.len(), BLOCK_TYPES.len());
}

#[test]
fn blocks_come_in_document_order_with_their_ids() {
    let out = call_lesson_text(&doc(&json!(samples())));
    let ids: Vec<&str> = out
        .lines()
        .filter(|l| l.starts_with('['))
        .filter_map(|l| l.split(']').next())
        .collect();
    let want: Vec<String> = samples()
        .iter()
        .flat_map(|b| {
            let id = b["id"].as_str().unwrap_or_default().to_owned();
            let mut v = vec![format!("[{id}")];
            if id == "mc" {
                v.push("  [in".to_owned());
            }
            v
        })
        .collect();
    let top: Vec<&str> = ids.clone();
    assert_eq!(
        top,
        want.iter()
            .map(String::as_str)
            .filter(|s| !s.starts_with(' '))
            .collect::<Vec<_>>()
    );
}

#[test]
fn no_solution_ever_reaches_the_text() {
    let out = call_lesson_text(&doc(&json!(samples())));
    for sentinel in [
        "SENT_",
        "correct",
        "feedback",
        "rubric",
        "SENT_BACK",
        "highlight",
    ] {
        assert!(!out.contains(sentinel), "{sentinel} leaked:\n{out}");
    }
    // The sentinel prefix covers: correct option id, option feedback, blank
    // answers, fill_blank and order_steps feedback, flashcard back, rubric,
    // rubric_points, skill and lang.
}

#[test]
fn order_steps_are_never_in_the_stored_order() {
    let render = |texts: &[&str]| {
        let steps: Vec<Value> = texts
            .iter()
            .enumerate()
            .map(|(i, t)| json!({"id": format!("s{i}"), "text": t}))
            .collect();
        text(&json!({"id": "o", "type": "order_steps", "prompt": "P", "steps": steps}))
    };
    let listed = |out: &str| -> Vec<String> {
        out.lines()
            .filter_map(|l| l.strip_prefix("    - "))
            .map(str::to_owned)
            .collect()
    };
    // Stored order is not the sorted one: sorted is shown.
    let out = listed(&render(&["Gamma", "Alpha", "Beta"]));
    assert_eq!(out, ["Alpha", "Beta", "Gamma"]);
    // Stored order is the sorted one: reversed instead.
    let out = listed(&render(&["Alpha", "Beta", "Gamma"]));
    assert_eq!(out, ["Gamma", "Beta", "Alpha"]);
}

#[test]
fn missing_component_fallback_keeps_exercises_without_their_solution() {
    let out = text(
        &json!({"id": "mc", "type": "missing_component", "wanted": "w", "purpose": "Why",
        "fallback": [
            {"id": "q", "type": "quiz_single", "question": "Inner?",
             "options": [{"id": "a", "text": "X", "feedback": "SENT_F"}, {"id": "SENT_C", "text": "Y", "feedback": "SENT_G"}],
             "correct": "SENT_C"},
            {"id": "f", "type": "flashcard", "front": "Fr", "back": "SENT_B"}
        ]}),
    );
    assert_eq!(
        out,
        "[mc] missing_component: Why\n  [q] quiz_single: Inner?\n    - X\n    - Y\n  [f] flashcard: Fr"
    );
    assert!(!out.contains("SENT_"));
}

#[test]
fn an_unknown_type_is_only_its_id_and_type() {
    let out = text(&json!({"id": "z", "type": "hologram", "text": "SENT_SECRET"}));
    assert_eq!(out, "[z] hologram");
}

#[test]
fn a_document_without_blocks_is_empty() {
    assert_eq!(call_lesson_text(&json!({})), "");
}
