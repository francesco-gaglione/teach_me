//! Tutor checks of the Socratic suites (ticket 18 `2.4) on the tool calls of
//! one turn and the assistant's text: the order of the calls and the levels the
//! text cites against the `summary` tool. Pure functions, tested on scripted
//! calls (the tools themselves are ticket 40).

use regex::Regex;
use serde_json::Value;

use crate::checks::{Check, Want, strict_object_problem};

pub const TOOL_ORDER: &str = "tool_order";
pub const LEVELS_MATCH_SUMMARY: &str = "levels_match_summary";

const SUMMARY_TOOL: &str = "summary";
const LEVELS_FIELD: &str = "levels";

/// `tool_order` (in `expect.tools`): the listed tools were called in this
/// relative order within the turn, e.g. `["grade_answer", "next_question"]`.
/// The first call of each listed tool must come after the first call of the
/// one before it, so a `next_question` before the `grade_answer` fails even
/// if another follows. Other tools may sit between; a listed tool that was not
/// called is left out (`called` says whether it had to be).
#[must_use]
pub fn tool_order(order: &Value, calls: &[(String, Value)]) -> Check {
    let name = TOOL_ORDER;
    let Some(list) = order.as_array().filter(|a| a.iter().all(Value::is_string)) else {
        return Check::of(name, false, || {
            "`tool_order` must be a list of tool names".into()
        });
    };
    let first: Vec<(&str, usize)> = list
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|t| calls.iter().position(|(c, _)| c == t).map(|i| (t, i)))
        .collect();
    let broken = first.windows(2).find(|w| w[1].1 < w[0].1);
    Check::of(name, broken.is_none(), || {
        let w = broken.map_or(("", ""), |w| (w[0].0, w[1].0));
        let seen: Vec<&str> = calls.iter().map(|(c, _)| c.as_str()).collect();
        format!("`{}` was expected before `{}`; calls: {seen:?}", w.0, w.1)
    })
}

/// One skill of the summary: its key, an optional display name, its level.
struct Entry {
    labels: Vec<String>,
    level: u64,
}

/// The levels of the summary input: `{"key": level}` or a list of `{"skill_key"
/// | "key", "name"?, "level"}`.
fn entries(input: &Value, field: &str) -> Vec<Entry> {
    let entry = |key: &str, name: Option<&str>, level: u64| {
        let mut labels = vec![key.to_lowercase(), key.replace('_', " ").to_lowercase()];
        labels.extend(name.map(str::to_lowercase));
        labels.dedup();
        Entry { labels, level }
    };
    match input.get(field) {
        Some(Value::Object(o)) => o
            .iter()
            .filter_map(|(k, v)| Some(entry(k, None, v.as_u64()?)))
            .collect(),
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|e| {
                let key = e
                    .get("skill_key")
                    .or_else(|| e.get("key"))
                    .and_then(Value::as_str)?;
                Some(entry(
                    key,
                    e.get("name").and_then(Value::as_str),
                    e.get("level")?.as_u64()?,
                ))
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// A level written as "level 3", "livello: 3", "lv 3", "3/5", or a bare
/// number right after the label ("ownership: 3").
const LEVEL_PATTERN: &str = r"(?i)(?:\blevel|\blivello|\blvl?\.?|\bliv\.)\s*[:=]?\s*(\d)|(\d)\s*/\s*5|^[\s:=(\-–]{0,4}(\d)\b";
/// A level citation with no skill around it (used when there is no summary).
const ANY_LEVEL_PATTERN: &str =
    r"(?i)(?:\blevel|\blivello|\blvl?\.?|\bliv\.)\s*[:=]?\s*\d|\d\s*/\s*5";

fn cited(re: &Regex, window: &str) -> Option<u64> {
    let c = re.captures(window)?;
    (1..=3)
        .find_map(|i| c.get(i))
        .and_then(|m| m.as_str().parse().ok())
}

/// Start offsets of whole-word occurrences of `label` in `text` (both lowercase).
fn occurrences(text: &str, label: &str) -> Vec<(usize, usize)> {
    if label.is_empty() {
        return Vec::new();
    }
    text.match_indices(label)
        .filter(|(i, _)| {
            let before = text[..*i].chars().next_back();
            let after = text[i + label.len()..].chars().next();
            !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
        })
        .map(|(i, _)| (i, i + label.len()))
        .collect()
}

/// `levels_match_summary`: the levels the text cites for the skills of the
/// `summary` tool input are the ones in that input (the text must not
/// recompute them). For each skill, the words between its mention (key, key
/// with spaces, or name) and the next mention of any skill or the end of the
/// line are read for a level; a skill the text names without a level has
/// nothing to contradict. Level citations with no `summary` call in the turn
/// fail. `true` or `{"tool": "summary", "field": "levels"}`.
#[must_use]
pub fn levels_match_summary(spec: &Value, text: &str, calls: &[(String, Value)]) -> Check {
    let name = LEVELS_MATCH_SUMMARY;
    let tool = spec
        .get("tool")
        .and_then(Value::as_str)
        .unwrap_or(SUMMARY_TOOL);
    let field = spec
        .get("field")
        .and_then(Value::as_str)
        .unwrap_or(LEVELS_FIELD);
    let (Ok(level), Ok(any_level)) = (Regex::new(LEVEL_PATTERN), Regex::new(ANY_LEVEL_PATTERN))
    else {
        return Check::skipped(name, "internal pattern error");
    };
    let Some((_, input)) = calls.iter().rev().find(|(n, _)| n == tool) else {
        let cites = any_level.is_match(text);
        return Check::of(name, !cites, || {
            format!("the text cites levels but there is no `{tool}` call in the turn")
        });
    };
    let entries = entries(input, field);
    if entries.is_empty() {
        return Check::of(name, false, || {
            format!("`{tool}.{field}` has no readable levels")
        });
    }
    let lower = text.to_lowercase();
    // Every mention of any skill, to cut each window at the next one.
    let mut marks: Vec<(usize, usize, usize)> = entries
        .iter()
        .enumerate()
        .flat_map(|(n, e)| {
            e.labels
                .iter()
                .flat_map(|l| occurrences(&lower, l))
                .map(move |(s, t)| (s, t, n))
        })
        .collect();
    marks.sort_unstable_by_key(|m| (m.0, std::cmp::Reverse(m.1)));
    // Longer labels first at the same place: "borrow checker" over "borrow".
    marks.dedup_by(|b, a| b.0 < a.1);
    let mut wrong = Vec::new();
    for (i, (_, end, n)) in marks.iter().enumerate() {
        let stop = marks.get(i + 1).map_or(lower.len(), |m| m.0);
        let line_end = lower[*end..].find('\n').map_or(lower.len(), |p| end + p);
        let window = &lower[*end..stop.min(line_end).max(*end)];
        if let Some(c) = cited(&level, window)
            && c != entries[*n].level
        {
            wrong.push(format!(
                "`{}` cited at {c}, summary says {}",
                entries[*n].labels[0], entries[*n].level
            ));
        }
    }
    Check::of(name, wrong.is_empty(), || wrong.join("; "))
}

/// Why the value of one of this module's keys cannot be read, or `None`.
#[must_use]
pub fn value_problem(key: &str, v: &Value) -> Option<String> {
    match key {
        LEVELS_MATCH_SUMMARY => match v {
            Value::Bool(_) => None,
            _ => strict_object_problem(
                key,
                v,
                &[("tool", Want::Str, false), ("field", Want::Str, false)],
            ),
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::Status;
    use serde_json::json;

    fn calls(names: &[&str]) -> Vec<(String, Value)> {
        names.iter().map(|n| ((*n).to_owned(), json!({}))).collect()
    }

    #[test]
    fn tools_come_in_the_expected_order() {
        let order = json!(["grade_answer", "next_question"]);
        assert_eq!(
            tool_order(&order, &calls(&["grade_answer", "next_question"])).status,
            Status::Pass
        );
        assert_eq!(
            tool_order(
                &order,
                &calls(&["grade_answer", "save_note", "next_question"])
            )
            .status,
            Status::Pass
        );
        let wrong = tool_order(&order, &calls(&["next_question", "grade_answer"]));
        assert_eq!(wrong.status, Status::Fail);
        assert!(wrong.detail.contains("grade_answer"), "{}", wrong.detail);
        // A question before the grading fails even when another question follows it.
        let twice = calls(&["next_question", "grade_answer", "next_question"]);
        assert_eq!(tool_order(&order, &twice).status, Status::Fail);
        // A tool that was not called does not break the order (that is `called`'s job).
        assert_eq!(
            tool_order(&order, &calls(&["next_question"])).status,
            Status::Pass
        );
        assert_eq!(tool_order(&json!([]), &[]).status, Status::Pass);
        assert_eq!(tool_order(&json!("grade_answer"), &[]).status, Status::Fail);
    }

    fn summary(levels: &Value) -> Vec<(String, Value)> {
        vec![("summary".to_owned(), json!({"levels": levels}))]
    }

    #[test]
    fn cited_levels_equal_the_summary() {
        let spec = json!(true);
        let map = summary(&json!({"ownership": 3, "borrow_checker": 2}));
        let ok = "Ownership: livello 3. Borrow checker: livello 2 su 5.";
        assert_eq!(levels_match_summary(&spec, ok, &map).status, Status::Pass);
        let inline = "Ecco il quadro: ownership livello 3, borrow checker 2/5.";
        assert_eq!(
            levels_match_summary(&spec, inline, &map).status,
            Status::Pass
        );
        let bad = "Ownership: livello 4.\nBorrow checker: livello 2.";
        let c = levels_match_summary(&spec, bad, &map);
        assert_eq!(c.status, Status::Fail);
        assert!(
            c.detail.contains("ownership") && c.detail.contains("cited at 4"),
            "{}",
            c.detail
        );
    }

    #[test]
    fn the_longest_label_wins_where_two_overlap() {
        let spec = json!(true);
        let map = summary(&json!({"borrow": 1, "borrow_checker": 3}));
        let bad = levels_match_summary(&spec, "Borrow checker: livello 1.", &map);
        assert_eq!(bad.status, Status::Fail, "{}", bad.detail);
        assert_eq!(
            levels_match_summary(&spec, "Borrow checker: livello 3.", &map).status,
            Status::Pass
        );
    }

    #[test]
    fn a_level_is_not_taken_from_the_next_skill() {
        let spec = json!(true);
        let map = summary(&json!({"ownership": 3, "borrow_checker": 2}));
        // "level 2" belongs to the borrow checker, not to ownership.
        let text = "Ownership e borrow checker level 2.";
        assert_eq!(levels_match_summary(&spec, text, &map).status, Status::Pass);
        // A skill named without a level has nothing to contradict.
        assert_eq!(
            levels_match_summary(&spec, "Hai lavorato su ownership.", &map).status,
            Status::Pass
        );
    }

    #[test]
    fn the_summary_may_be_a_list_with_names() {
        let list = summary(&json!([
            {"skill_key": "own", "name": "Possesso del valore", "level": 4},
            {"skill_key": "mut", "name": "Mutabilità", "level": 1}
        ]));
        let spec = json!(true);
        assert_eq!(
            levels_match_summary(
                &spec,
                "Possesso del valore: livello 4; Mutabilità: livello 1.",
                &list
            )
            .status,
            Status::Pass
        );
        assert_eq!(
            levels_match_summary(&spec, "Mutabilità: livello 3.", &list).status,
            Status::Fail
        );
    }

    #[test]
    fn levels_without_a_summary_call_fail() {
        let spec = json!(true);
        assert_eq!(
            levels_match_summary(
                &spec,
                "Sei a livello 3 su ownership.",
                &calls(&["next_question"])
            )
            .status,
            Status::Fail
        );
        assert_eq!(
            levels_match_summary(&spec, "Ora una domanda.", &calls(&["next_question"])).status,
            Status::Pass
        );
        // An empty or unreadable summary cannot vouch for anything.
        let empty = vec![("summary".to_owned(), json!({"levels": {}}))];
        assert_eq!(
            levels_match_summary(&spec, "ownership 3", &empty).status,
            Status::Fail
        );
    }

    #[test]
    fn the_tool_and_field_can_be_renamed() {
        let spec = json!({"tool": "branch_summary", "field": "skills"});
        let c = vec![("branch_summary".to_owned(), json!({"skills": {"own": 2}}))];
        assert_eq!(
            levels_match_summary(&spec, "own: livello 2", &c).status,
            Status::Pass
        );
        assert_eq!(
            levels_match_summary(&spec, "own: livello 5", &c).status,
            Status::Fail
        );
        assert!(value_problem(LEVELS_MATCH_SUMMARY, &json!({"tol": "x"})).is_some());
        assert!(value_problem(LEVELS_MATCH_SUMMARY, &spec).is_none());
    }
}
