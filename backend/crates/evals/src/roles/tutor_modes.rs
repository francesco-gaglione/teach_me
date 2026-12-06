//! The Tutor modes suite (`tutor/modes`, ADR 0022): the modes the cases can
//! name, the text of their prompt files and the load-time check of a case.
//! Every mode runs on the production path (`tutor_session`).

use serde_json::Value;

pub const MODES: [&str; 5] = ["interview", "free", "diagnostic", "assessment", "surprise"];
const SLOT_KINDS: [&str; 5] = [
    "diagnostic",
    "branch",
    "final_skill",
    "integrated",
    "surprise",
];
const VERDICTS: [&str; 4] = ["correct", "partial", "incorrect", "pending"];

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
        if !slots.iter().any(|s| s["slot_id"] == id) {
            return Some(format!("`pending_slot` `{id}` is not in `slots`"));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
    fn every_mode_has_its_prompt_text() {
        for m in MODES {
            assert!(mode_text(m).is_some(), "{m}");
        }
    }
}
