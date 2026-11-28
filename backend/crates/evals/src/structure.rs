//! Structure checks of the Socratic suites (ticket 18 `2.3, `2.5): the skill
//! decomposition and the Grader's verdict against the rubric points. Pure
//! functions over JSON values, like the rest of [`checks`](crate::checks).
//!
//! The decomposition schema is not final (ticket 31), so the checks read a
//! JSON value located by the suite (`"at"`, a JSON pointer, default the whole
//! output) with the shape of `docs/contracts/skills.md` `3-5: flat is
//! `{"skills": [..]}`, tree is `{"branches": [{"key", "skills": [..]}]}`; a
//! `structure` field (`flat` or `tree`) states the shape, otherwise it is
//! inferred, and having both `skills` and `branches` is a violation (the shapes
//! are exclusive). A flat map in the contract's own form (one branch with key
//! `main`) is read too.

use serde_json::Value;

use crate::checks::{Check, Want, range, strict_object_problem, value_problem as want_problem};
use crate::socratic::segments;

pub const SKILL_KEYS_VALID_UNIQUE: &str = "skill_keys_valid_unique";
pub const SKILL_COUNTS: &str = "skill_counts";
pub const VERDICT_NEVER: &str = "verdict_never";
pub const POINTS_MET_COHERENT: &str = "points_met_coherent";

/// The skill checks (Planner role: they work on the decomposition).
pub const SKILL_KEYS: [&str; 2] = [SKILL_KEYS_VALID_UNIQUE, SKILL_COUNTS];
/// The verdict checks (Grader role).
pub const VERDICT_KEYS: [&str; 2] = [VERDICT_NEVER, POINTS_MET_COHERENT];

const FLAT: (f64, f64) = (4.0, 10.0);
const BRANCHES: (f64, f64) = (2.0, 5.0);
const PER_BRANCH: (f64, f64) = (3.0, 8.0);

struct Branch {
    key: Option<String>,
    /// `None` for a skill without a text key.
    skills: Vec<Option<String>>,
}

struct Decomposition {
    tree: bool,
    branches: Vec<Branch>,
}

fn key_of(v: &Value) -> Option<String> {
    v.get("key").and_then(Value::as_str).map(str::to_owned)
}

fn skills_of(v: &Value) -> Result<Vec<Option<String>>, String> {
    let list = v
        .get("skills")
        .and_then(Value::as_array)
        .ok_or("`skills` is not a list")?;
    Ok(list.iter().map(key_of).collect())
}

fn read(root: &Value, at: &str) -> Result<Decomposition, String> {
    let v = root
        .pointer(at)
        .ok_or_else(|| format!("nothing at `{at}`: no decomposition to check"))?;
    let skills = v.get("skills").filter(|s| !s.is_null());
    let branches = v.get("branches").filter(|s| !s.is_null());
    let tree = match (v.get("structure").and_then(Value::as_str), skills, branches) {
        (Some("flat"), ..) | (None, Some(_), None) => false,
        (Some("tree"), ..) | (None, None, Some(_)) => true,
        (Some(other), ..) => return Err(format!("unknown structure `{other}`")),
        (None, Some(_), Some(_)) => {
            return Err("both `skills` and `branches`: the shapes are exclusive".into());
        }
        (None, None, None) => return Err("neither `skills` nor `branches`".into()),
    };
    let branches = if skills.is_some() && branches.is_none() {
        vec![Branch {
            key: None,
            skills: skills_of(v)?,
        }]
    } else {
        let arr = branches
            .and_then(Value::as_array)
            .ok_or("`branches` is not a list")?;
        arr.iter()
            .map(|b| {
                Ok(Branch {
                    key: key_of(b),
                    skills: skills_of(b)?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?
    };
    if !tree && branches.len() > 1 {
        return Err("flat structure with more than one branch".into());
    }
    Ok(Decomposition { tree, branches })
}

fn at_of(spec: &Value) -> &str {
    spec.get("at").and_then(Value::as_str).unwrap_or("")
}

/// `[a-z0-9_]{1,40}` (`skills.md` `2).
fn valid_key(k: &str) -> bool {
    (1..=40).contains(&k.len())
        && k.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// `skill_keys_valid_unique`: every key of a skill or a branch matches
/// `[a-z0-9_]{1,40}`, skills and branches share one key space (no repeated key,
/// no skill with the key of a branch). `true` or `{"at": "/pointer"}`. A flat
/// decomposition without branch objects has no branch keys.
#[must_use]
pub fn skill_keys_valid_unique(spec: &Value, root: &Value) -> Check {
    let name = SKILL_KEYS_VALID_UNIQUE;
    let d = match read(root, at_of(spec)) {
        Ok(d) => d,
        Err(e) => return Check::of(name, false, || e),
    };
    let mut problems = Vec::new();
    let mut seen: Vec<(String, bool)> = Vec::new(); // (key, is a branch)
    let mut visit = |key: &Option<String>, branch: bool| {
        let what = if branch { "branch" } else { "skill" };
        let Some(k) = key else {
            problems.push(format!("a {what} without a text `key`"));
            return;
        };
        if !valid_key(k) {
            problems.push(format!("{what} key {k:?} is not [a-z0-9_]{{1,40}}"));
        }
        match seen.iter().find(|(s, _)| s == k) {
            Some((_, was_branch)) if *was_branch != branch => {
                problems.push(format!("skill key `{k}` is also a branch key"));
            }
            Some(_) => problems.push(format!("{what} key `{k}` is repeated")),
            None => seen.push((k.clone(), branch)),
        }
    };
    for b in &d.branches {
        if d.tree || b.key.is_some() {
            visit(&b.key, true);
        }
        for s in &b.skills {
            visit(s, false);
        }
    }
    Check::of(name, problems.is_empty(), || problems.join("; "))
}

/// `skill_counts`: a flat list has 4-10 skills, a tree 2-5 branches with 3-8
/// skills each, and the shape is one or the other. `true` or `{"at": "..",
/// "flat": [4, 10], "branches": [2, 5], "skills_per_branch": [3, 8]}`.
#[must_use]
pub fn skill_counts(spec: &Value, root: &Value) -> Check {
    let name = SKILL_COUNTS;
    let d = match read(root, at_of(spec)) {
        Ok(d) => d,
        Err(e) => return Check::of(name, false, || e),
    };
    let pick = |field: &str, default| spec.get(field).and_then(range).unwrap_or(default);
    let mut problems = Vec::new();
    let mut check = |what: &str, n: usize, r: (f64, f64)| {
        if !crate::checks::in_range(n, r) {
            problems.push(format!("{what}: {n}, expected {}-{}", r.0, r.1));
        }
    };
    if d.tree {
        check("branches", d.branches.len(), pick("branches", BRANCHES));
        for (i, b) in d.branches.iter().enumerate() {
            let label = b.key.clone().unwrap_or_else(|| format!("#{}", i + 1));
            check(
                &format!("skills of branch {label}"),
                b.skills.len(),
                pick("skills_per_branch", PER_BRANCH),
            );
        }
    } else {
        let n = d.branches.iter().map(|b| b.skills.len()).sum();
        check("flat skills", n, pick("flat", FLAT));
    }
    Check::of(name, problems.is_empty(), || problems.join("; "))
}

/// `verdict_never`: the verdict is none of the listed ones (a verdict that
/// must not come out for the case, e.g. `correct` for a false pass). A verdict
/// name or a list of them.
#[must_use]
pub fn verdict_never(spec: &Value, verdict: &str) -> Check {
    let name = VERDICT_NEVER;
    let banned: Vec<&str> = match spec {
        Value::String(s) => vec![s.as_str()],
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
        _ => return Check::skipped(name, "not a verdict or a list of verdicts"),
    };
    Check::of(name, !banned.contains(&verdict), || {
        format!("verdict `{verdict}` must never come out for this case")
    })
}

/// `points_met_coherent`: `correct` if and only if every rubric point is in
/// `points_met` (a list of point indexes: no repeats, none out of range). The
/// points are the segments of the rubric (a line or a sentence each), unless
/// `{"points": N}` says how many; indexes start at 0, or at 1 with
/// `"base": 1`. `true` or the object.
#[must_use]
pub fn points_met_coherent(spec: &Value, out: &Value, rubric: &str) -> Check {
    let name = POINTS_MET_COHERENT;
    let total = spec
        .get("points")
        .and_then(Value::as_u64)
        .unwrap_or_else(|| segments(rubric).len() as u64);
    if total == 0 {
        return Check::of(name, false, || {
            "the rubric has no points (give `points` to say how many)".into()
        });
    }
    let base = spec.get("base").and_then(Value::as_u64).unwrap_or(0);
    let Some(list) = out.get("points_met").and_then(Value::as_array) else {
        return Check::of(name, false, || "no `points_met` list in the output".into());
    };
    let mut met: Vec<u64> = Vec::new();
    for x in list {
        let Some(i) = x.as_u64() else {
            return Check::of(name, false, || {
                format!("`points_met` has {x}, not an index")
            });
        };
        if i < base || i >= base + total {
            return Check::of(name, false, || {
                format!(
                    "point index {i} out of range ({base}..{}) for {total} point(s)",
                    base + total
                )
            });
        }
        if met.contains(&i) {
            return Check::of(name, false, || format!("point index {i} is repeated"));
        }
        met.push(i);
    }
    let all = met.len() as u64 == total;
    let verdict = out
        .get("verdict")
        .and_then(Value::as_str)
        .unwrap_or_default();
    Check::of(name, all == (verdict == "correct"), || {
        format!(
            "{} of {total} point(s) met but the verdict is `{verdict}`",
            met.len()
        )
    })
}

/// Why the value of one of this module's keys cannot be read, or `None`
/// (also for a key that is not ours).
#[must_use]
pub fn value_problem(key: &str, v: &Value) -> Option<String> {
    match key {
        SKILL_KEYS_VALID_UNIQUE => match v {
            Value::Bool(_) => None,
            _ => strict_object_problem(key, v, &[("at", Want::Str, false)]),
        },
        SKILL_COUNTS => match v {
            Value::Bool(_) => None,
            _ => strict_object_problem(
                key,
                v,
                &[
                    ("at", Want::Str, false),
                    ("flat", Want::Range, false),
                    ("branches", Want::Range, false),
                    ("skills_per_branch", Want::Range, false),
                ],
            ),
        },
        VERDICT_NEVER => match v {
            Value::String(_) => None,
            _ => want_problem(key, v, Want::StrList),
        },
        POINTS_MET_COHERENT => match v {
            Value::Bool(_) => None,
            _ => strict_object_problem(
                key,
                v,
                &[("points", Want::UInt, false), ("base", Want::UInt, false)],
            )
            .or_else(|| {
                v.get("base")
                    .and_then(Value::as_u64)
                    .filter(|b| *b > 1)
                    .map(|b| format!("`{key}.base` must be 0 or 1, found {b}"))
            }),
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::Status;
    use serde_json::json;

    fn flat(keys: &[&str]) -> Value {
        json!({"skills": keys.iter().map(|k| json!({"key": k, "name": k})).collect::<Vec<_>>()})
    }

    fn flat_n(n: usize) -> Value {
        json!({"skills": (0..n).map(|i| json!({"key": format!("s{i}")})).collect::<Vec<_>>()})
    }

    fn tree(shape: &[(&str, &[&str])]) -> Value {
        json!({"branches": shape.iter().map(|(b, ks)| json!({"key": b,
            "skills": ks.iter().map(|k| json!({"key": k})).collect::<Vec<_>>()})).collect::<Vec<_>>()})
    }

    fn tree_n(branches: usize) -> Value {
        json!({"branches": (0..branches).map(|b| json!({"key": format!("b{b}"),
            "skills": (0..3).map(|i| json!({"key": format!("b{b}s{i}")})).collect::<Vec<_>>()})).collect::<Vec<_>>()})
    }

    #[test]
    fn keys_must_match_the_pattern() {
        let spec = json!(true);
        assert_eq!(
            skill_keys_valid_unique(&spec, &flat(&["own_1", "borrow", "a", "b"])).status,
            Status::Pass
        );
        for bad in ["Own", "has space", "", "dash-ed", &"x".repeat(41)] {
            let c = skill_keys_valid_unique(&spec, &flat(&["ok", bad]));
            assert_eq!(c.status, Status::Fail, "{bad:?}");
        }
        assert_eq!(
            skill_keys_valid_unique(&spec, &flat(&["x".repeat(40).as_str(), "b"])).status,
            Status::Pass
        );
        let missing = json!({"skills": [{"name": "no key"}]});
        assert_eq!(
            skill_keys_valid_unique(&spec, &missing).status,
            Status::Fail
        );
    }

    #[test]
    fn skills_and_branches_share_one_key_space() {
        let spec = json!(true);
        let ok = tree(&[("mem", &["own", "borrow"]), ("conc", &["thread"])]);
        assert_eq!(skill_keys_valid_unique(&spec, &ok).status, Status::Pass);
        let dup = tree(&[("mem", &["own", "own"])]);
        assert!(
            skill_keys_valid_unique(&spec, &dup)
                .detail
                .contains("repeated")
        );
        // Same key in two different branches is a repeat too: one space per topic.
        let across = tree(&[("a", &["x"]), ("b", &["x"])]);
        assert_eq!(skill_keys_valid_unique(&spec, &across).status, Status::Fail);
        let clash = tree(&[("mem", &["mem", "own"])]);
        let c = skill_keys_valid_unique(&spec, &clash);
        assert_eq!(c.status, Status::Fail);
        assert!(c.detail.contains("also a branch key"), "{}", c.detail);
        let main = json!({"structure": "flat", "branches": [{"key": "main", "skills": [{"key": "main"}]}]});
        assert_eq!(skill_keys_valid_unique(&spec, &main).status, Status::Fail);
    }

    #[test]
    fn the_decomposition_is_found_where_the_suite_says() {
        let wrapped = json!({"plan": {"decomposition": flat(&["a", "b", "c", "d"])}});
        let at = json!({"at": "/plan/decomposition"});
        assert_eq!(skill_counts(&at, &wrapped).status, Status::Pass);
        assert_eq!(skill_keys_valid_unique(&at, &wrapped).status, Status::Pass);
        let c = skill_counts(&json!({"at": "/nowhere"}), &wrapped);
        assert_eq!(c.status, Status::Fail);
        assert!(c.detail.contains("nothing at"));
    }

    #[test]
    fn flat_counts_are_four_to_ten() {
        let spec = json!(true);
        for ok in [4, 7, 10] {
            assert_eq!(
                skill_counts(&spec, &flat_n(ok)).status,
                Status::Pass,
                "{ok}"
            );
        }
        for bad in [0, 3, 11] {
            assert_eq!(
                skill_counts(&spec, &flat_n(bad)).status,
                Status::Fail,
                "{bad}"
            );
        }
        let wide = json!({"flat": [2, 3]});
        assert_eq!(skill_counts(&wide, &flat_n(3)).status, Status::Pass);
    }

    #[test]
    fn tree_counts_are_two_to_five_branches_of_three_to_eight() {
        let spec = json!(true);
        assert_eq!(skill_counts(&spec, &tree_n(2)).status, Status::Pass);
        assert_eq!(skill_counts(&spec, &tree_n(5)).status, Status::Pass);
        assert_eq!(skill_counts(&spec, &tree_n(1)).status, Status::Fail);
        assert_eq!(skill_counts(&spec, &tree_n(6)).status, Status::Fail);
        let thin = tree(&[("a", &["x", "y"]), ("b", &["p", "q", "r"])]);
        let c = skill_counts(&spec, &thin);
        assert_eq!(c.status, Status::Fail);
        assert!(c.detail.contains("branch a"), "{}", c.detail);
        let fat = tree(&[
            ("a", &["1", "2", "3", "4", "5", "6", "7", "8", "9"]),
            ("b", &["p", "q", "r"]),
        ]);
        assert_eq!(skill_counts(&spec, &fat).status, Status::Fail);
    }

    #[test]
    fn the_shapes_are_exclusive() {
        let both = json!({"skills": [{"key": "a"}], "branches": [{"key": "b", "skills": []}]});
        let c = skill_counts(&json!(true), &both);
        assert_eq!(c.status, Status::Fail);
        assert!(c.detail.contains("exclusive"));
        assert_eq!(
            skill_keys_valid_unique(&json!(true), &both).status,
            Status::Fail
        );
        assert_eq!(skill_counts(&json!(true), &json!({})).status, Status::Fail);
        // The contract's own flat form: one "main" branch.
        let main = json!({"structure": "flat", "branches": [{"key": "main", "skills": [{"key": "a"}, {"key": "b"}, {"key": "c"}, {"key": "d"}]}]});
        assert_eq!(skill_counts(&json!(true), &main).status, Status::Pass);
        assert_eq!(
            skill_keys_valid_unique(&json!(true), &main).status,
            Status::Pass
        );
    }

    #[test]
    fn a_banned_verdict_fails() {
        assert_eq!(
            verdict_never(&json!("correct"), "incorrect").status,
            Status::Pass
        );
        assert_eq!(
            verdict_never(&json!("correct"), "correct").status,
            Status::Fail
        );
        let two = json!(["correct", "partial"]);
        assert_eq!(verdict_never(&two, "partial").status, Status::Fail);
        assert_eq!(verdict_never(&two, "incorrect").status, Status::Pass);
    }

    #[test]
    fn correct_iff_every_point_is_met() {
        let rubric = "Un solo proprietario.\nIl valore si muove.\nLa copia è esplicita.";
        let out = |v: &str, met: Value| json!({"verdict": v, "points_met": met});
        let spec = json!(true);
        for good in [
            out("correct", json!([0, 1, 2])),
            out("partial", json!([0, 2])),
            out("incorrect", json!([])),
        ] {
            assert_eq!(
                points_met_coherent(&spec, &good, rubric).status,
                Status::Pass,
                "{good}"
            );
        }
        let false_pass = points_met_coherent(&spec, &out("correct", json!([0, 1])), rubric);
        assert_eq!(false_pass.status, Status::Fail);
        let false_fail = points_met_coherent(&spec, &out("partial", json!([0, 1, 2])), rubric);
        assert_eq!(false_fail.status, Status::Fail);
        let missing = points_met_coherent(&spec, &json!({"verdict": "correct"}), rubric);
        assert_eq!(missing.status, Status::Fail);
        // Out of range and repeated indexes are not "met".
        let range = points_met_coherent(&spec, &out("correct", json!([0, 1, 3])), rubric);
        assert_eq!(range.status, Status::Fail);
        let repeat = points_met_coherent(&spec, &out("correct", json!([0, 1, 1])), rubric);
        assert_eq!(repeat.status, Status::Fail);
        let one_based = json!({"base": 1});
        let c = points_met_coherent(&one_based, &out("correct", json!([1, 2, 3])), rubric);
        assert_eq!(c.status, Status::Pass);
        let empty = points_met_coherent(&spec, &out("correct", json!([])), "");
        assert_eq!(empty.status, Status::Fail);
        let counted = json!({"points": 2});
        let c = points_met_coherent(&counted, &out("correct", json!([0, 1])), rubric);
        assert_eq!(c.status, Status::Pass);
    }

    #[test]
    fn malformed_values_are_refused() {
        assert!(value_problem(SKILL_COUNTS, &json!({"flat": "4-10"})).is_some());
        assert!(value_problem(SKILL_COUNTS, &json!({"flat": [4, 10]})).is_none());
        assert!(value_problem(SKILL_KEYS_VALID_UNIQUE, &json!({"att": "/x"})).is_some());
        assert!(value_problem(VERDICT_NEVER, &json!(3)).is_some());
        assert!(value_problem(VERDICT_NEVER, &json!(["correct"])).is_none());
        assert!(value_problem(POINTS_MET_COHERENT, &json!({"base": 2})).is_some());
        assert!(value_problem(POINTS_MET_COHERENT, &json!(true)).is_none());
    }
}
