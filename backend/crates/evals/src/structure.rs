//! Structure checks of the Socratic suites: the skill
//! decomposition and the Grader's verdict against the rubric points. Pure
//! functions over JSON values, like the rest of [`checks`](crate::checks).
//!
//! The decomposition schema is not final, so the checks read a
//! JSON value located by the suite (`"at"`, a JSON pointer, default the whole
//! output) with the shape of `docs/contracts/skills.md` `3-5: flat is
//! `{"skills": [..]}`, tree is `{"branches": [{"key", "skills": [..]}]}`; a
//! `structure` field (`flat` or `tree`) states the shape, otherwise it is
//! inferred, and having both `skills` and `branches` is a violation (the shapes
//! are exclusive). A flat map in the contract's own form (one branch with key
//! `main`) is read too.

use serde_json::Value;

use crate::checks::{
    Check, Want, in_range, range, strict_object_problem, value_problem as want_problem,
};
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

pub const SKILL_SHAPE_EXCLUSIVE: &str = "skill_shape_exclusive";
pub const SKILL_TEXT_LENGTHS: &str = "skill_text_lengths";
pub const SKILL_NAMES_UNIQUE: &str = "skill_names_unique";
pub const SKILL_NAME_NO_VERB_PREFIX: &str = "skill_name_no_verb_prefix";
pub const SKILL_KEYS_NO_MAIN: &str = "skill_keys_no_main";
pub const SKILL_KEYS_PRESERVED: &str = "skill_keys_preserved";
pub const RECORD_ASSIGNMENTS_COMPLETE: &str = "record_assignments_complete";
pub const RECORD_ASSIGNMENT_GROUPS: &str = "record_assignment_groups";

/// The per-run checks of the skill decomposition role, besides the two of
/// [`SKILL_KEYS`] (the cross-run `skill_stability` lives in the runner).
pub const DECOMPOSITION_KEYS: [&str; 8] = [
    SKILL_SHAPE_EXCLUSIVE,
    SKILL_TEXT_LENGTHS,
    SKILL_NAMES_UNIQUE,
    SKILL_NAME_NO_VERB_PREFIX,
    SKILL_KEYS_NO_MAIN,
    SKILL_KEYS_PRESERVED,
    RECORD_ASSIGNMENTS_COMPLETE,
    RECORD_ASSIGNMENT_GROUPS,
];

/// A key of the decomposition output that names a branch, with its skills.
fn branch_values(root: &Value) -> &[Value] {
    root.get("branches")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn flat_values(root: &Value) -> &[Value] {
    root.get("skills")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// Every skill of the output, flat or under a branch.
fn skill_values(root: &Value) -> Vec<&Value> {
    flat_values(root)
        .iter()
        .chain(branch_values(root).iter().flat_map(|b| {
            b.get("skills")
                .and_then(Value::as_array)
                .map_or(&[][..], Vec::as_slice)
        }))
        .collect()
}

fn text_of<'a>(v: &'a Value, field: &str) -> &'a str {
    v.get(field).and_then(Value::as_str).unwrap_or_default()
}

/// `skill_shape_exclusive`: `structure` is `flat` or `tree`, a flat output has no
/// branches and a tree no top-level skills; `{"expect": "flat"|"tree"}` also
/// pins the shape.
#[must_use]
pub fn skill_shape_exclusive(spec: &Value, root: &Value) -> Check {
    let name = SKILL_SHAPE_EXCLUSIVE;
    let structure = root.get("structure").and_then(Value::as_str);
    let mut problems = Vec::new();
    match structure {
        Some("flat") if !branch_values(root).is_empty() => {
            problems.push("a flat output with branches".to_owned());
        }
        Some("tree") if !flat_values(root).is_empty() => {
            problems.push("a tree output with top-level skills".to_owned());
        }
        Some("flat" | "tree") => {}
        Some(other) => problems.push(format!("unknown structure `{other}`")),
        None => problems.push("`structure` is missing".to_owned()),
    }
    if let (Some(expect), Some(got)) = (spec.get("expect").and_then(Value::as_str), structure)
        && expect != got
    {
        problems.push(format!("expected a {expect} output, got {got}"));
    }
    Check::of(name, problems.is_empty(), || problems.join("; "))
}

/// `skill_text_lengths`: `{"name": [min, max], "description": [min, max]}`, in trimmed
/// characters, for every skill and branch name and every skill description.
#[must_use]
pub fn skill_text_lengths(spec: &Value, root: &Value) -> Check {
    let name = SKILL_TEXT_LENGTHS;
    let name_range = spec.get("name").and_then(range);
    let description_range = spec.get("description").and_then(range);
    let mut problems = Vec::new();
    let mut check = |what: &str, key: &str, text: &str, r: Option<(f64, f64)>| {
        let n = text.trim().chars().count();
        if let Some(r) = r
            && !in_range(n, r)
        {
            problems.push(format!(
                "{what} `{key}` has {n} characters, expected {}-{}",
                r.0, r.1
            ));
        }
    };
    for b in branch_values(root) {
        check("branch", text_of(b, "key"), text_of(b, "name"), name_range);
    }
    for s in skill_values(root) {
        let key = text_of(s, "key");
        check("skill name of", key, text_of(s, "name"), name_range);
        check(
            "skill description of",
            key,
            text_of(s, "description"),
            description_range,
        );
    }
    Check::of(name, problems.is_empty(), || problems.join("; "))
}

/// `skill_names_unique`: no two skills (all branches together) share a name once
/// normalised.
#[must_use]
pub fn skill_names_unique(root: &Value) -> Check {
    let mut seen: Vec<String> = Vec::new();
    let mut repeated = Vec::new();
    for s in skill_values(root) {
        let n = application::normalise_skill_name(text_of(s, "name"));
        if seen.contains(&n) {
            repeated.push(text_of(s, "name").to_owned());
        } else {
            seen.push(n);
        }
    }
    Check::of(SKILL_NAMES_UNIQUE, repeated.is_empty(), || {
        format!("repeated names: {repeated:?}")
    })
}

/// `skill_name_no_verb_prefix`: the first word of a skill name is not one of the
/// vague verbs. `true` uses the list of the Validator (`application::VAGUE_NAME_VERBS`,
/// the same for every language); `{"forbidden_prefixes": [..]}` replaces it.
#[must_use]
pub fn skill_name_no_verb_prefix(spec: &Value, root: &Value, _language: &str) -> Check {
    let listed: Vec<String> = spec
        .get("forbidden_prefixes")
        .and_then(Value::as_array)
        .map_or_else(
            || {
                application::VAGUE_NAME_VERBS
                    .iter()
                    .map(|s| (*s).to_owned())
                    .collect()
            },
            |a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_lowercase)
                    .collect()
            },
        );
    let bad: Vec<String> = skill_values(root)
        .into_iter()
        .map(|s| text_of(s, "name"))
        .filter(|n| {
            let first = n
                .split(|c: char| !c.is_alphanumeric())
                .find(|w| !w.is_empty())
                .unwrap_or_default()
                .to_lowercase();
            listed.contains(&first)
        })
        .map(str::to_owned)
        .collect();
    Check::of(SKILL_NAME_NO_VERB_PREFIX, bad.is_empty(), || {
        format!("names starting with a vague verb: {bad:?}")
    })
}

/// `skill_keys_no_main`: `main` is the key the backend gives to a flat list's
/// branch; a model-written skill or branch must not use it.
#[must_use]
pub fn skill_keys_no_main(root: &Value) -> Check {
    let uses_main = branch_values(root)
        .iter()
        .chain(skill_values(root))
        .any(|v| text_of(v, "key") == "main");
    Check::of(SKILL_KEYS_NO_MAIN, !uses_main, || {
        "a skill or a branch has the reserved key `main`".to_owned()
    })
}

/// A key listed in two of `keep`, `drop_ok` and `gone` would fail (or pass) every
/// run for a reason that is a typo in the case, not the model's output.
fn preserved_lists_overlap(key: &str, v: &Value) -> Option<String> {
    let mut seen: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
    for field in ["keep", "drop_ok", "gone"] {
        for k in v.get(field).and_then(Value::as_array).into_iter().flatten() {
            let Some(k) = k.as_str() else { continue };
            if let Some(first) = seen.insert(k, field) {
                return Some(format!(
                    "`{key}`: key `{k}` is listed in both `{first}` and `{field}`"
                ));
            }
        }
    }
    None
}

/// `skill_keys_preserved` (mission change): every key of `keep` is in the output (as
/// a skill or a branch); a key of `drop_ok` may go, but must not come back in
/// another role than it had in `previous` (`key -> was a branch`); a key of
/// `gone` (a skill the new mission puts out of scope, or one merged into another)
/// must not be in the output at all.
#[must_use]
pub fn skill_keys_preserved(
    spec: &Value,
    root: &Value,
    previous: &std::collections::HashMap<String, bool>,
) -> Check {
    let list = |field: &str| -> Vec<&str> {
        spec.get(field)
            .and_then(Value::as_array)
            .map_or_default(|a| a.iter().filter_map(Value::as_str).collect())
    };
    let branches: Vec<&str> = branch_values(root)
        .iter()
        .map(|b| text_of(b, "key"))
        .collect();
    let skills: Vec<&str> = skill_values(root)
        .into_iter()
        .map(|s| text_of(s, "key"))
        .collect();
    let mut problems = Vec::new();
    for key in list("keep") {
        if !branches.contains(&key) && !skills.contains(&key) {
            problems.push(format!("kept key `{key}` is missing"));
        }
    }
    for key in list("drop_ok") {
        let now_branch = branches.contains(&key);
        if (now_branch || skills.contains(&key))
            && let Some(was_branch) = previous.get(key)
            && *was_branch != now_branch
        {
            let (was, is) = if now_branch {
                ("skill", "branch")
            } else {
                ("branch", "skill")
            };
            problems.push(format!(
                "dropped key `{key}` came back as a {is} (it was a {was})"
            ));
        }
    }
    for key in list("gone") {
        let role = if branches.contains(&key) {
            "branch"
        } else if skills.contains(&key) {
            "skill"
        } else {
            continue;
        };
        problems.push(format!(
            "key `{key}` must be gone (out of scope or merged) but is still a {role}"
        ));
    }
    Check::of(SKILL_KEYS_PRESERVED, problems.is_empty(), || {
        problems.join("; ")
    })
}

/// The assignments as `(record_id, skill_key)` (an entry that is not one is
/// reported by the caller as missing).
fn assignments(root: &Value) -> Vec<(Option<u64>, Option<&str>)> {
    root.get("record_assignments")
        .and_then(Value::as_array)
        .map_or_default(|a| {
            a.iter()
                .map(|e| {
                    (
                        e.get("record_id").and_then(Value::as_u64),
                        e.get("skill_key").and_then(Value::as_str),
                    )
                })
                .collect()
        })
}

/// `record_assignments_complete`: one assignment per listed record number, no
/// duplicate, no unknown record, and each `skill_key` is a skill of the same
/// output (a branch key does not count).
#[must_use]
pub fn record_assignments_complete(spec: &Value, root: &Value) -> Check {
    let wanted: Vec<u64> = spec
        .get("records")
        .and_then(Value::as_array)
        .map_or_default(|a| a.iter().filter_map(Value::as_u64).collect());
    let skill_keys: Vec<&str> = skill_values(root)
        .into_iter()
        .map(|s| text_of(s, "key"))
        .collect();
    let mut problems = Vec::new();
    let mut seen: Vec<u64> = Vec::new();
    for (id, key) in assignments(root) {
        let Some(id) = id else {
            problems.push("an assignment without a numeric `record_id`".to_owned());
            continue;
        };
        if !wanted.contains(&id) {
            problems.push(format!("unknown record {id}"));
        } else if seen.contains(&id) {
            problems.push(format!("record {id} is assigned twice"));
        } else {
            seen.push(id);
        }
        match key {
            Some(k) if skill_keys.contains(&k) => {}
            Some(k) => problems.push(format!(
                "record {id} goes to `{k}`, which is not a skill of the output"
            )),
            None => problems.push(format!("record {id} has no `skill_key`")),
        }
    }
    let missing: Vec<u64> = wanted
        .iter()
        .copied()
        .filter(|n| !seen.contains(n))
        .collect();
    if !missing.is_empty() {
        problems.push(format!("records without an assignment: {missing:?}"));
    }
    Check::of(RECORD_ASSIGNMENTS_COMPLETE, problems.is_empty(), || {
        problems.join("; ")
    })
}

/// `record_assignment_groups`: the records of a `same_skill` pair go to one skill,
/// those of a `different_skill` pair to two. A pair with a record that is not
/// assigned cannot be satisfied and fails (the completeness check says why).
#[must_use]
pub fn record_assignment_groups(spec: &Value, root: &Value) -> Check {
    let placed: Vec<(u64, &str)> = assignments(root)
        .into_iter()
        .filter_map(|(id, key)| Some((id?, key?)))
        .collect();
    let skill_of = |n: u64| placed.iter().find(|(id, _)| *id == n).map(|(_, k)| *k);
    let mut problems = Vec::new();
    for (field, same) in [("same_skill", true), ("different_skill", false)] {
        for pair in spec
            .get(field)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let ids: Vec<u64> = pair
                .as_array()
                .map_or_default(|p| p.iter().filter_map(Value::as_u64).collect());
            let [a, b] = ids[..] else { continue };
            match (skill_of(a), skill_of(b)) {
                (Some(x), Some(y)) if (x == y) != same => problems.push(if same {
                    format!("records {a} and {b} must share a skill but go to `{x}` and `{y}`")
                } else {
                    format!("records {a} and {b} must not share a skill but both go to `{x}`")
                }),
                (Some(_), Some(_)) => {}
                _ => problems.push(format!("records {a} and {b} are not both assigned")),
            }
        }
    }
    Check::of(RECORD_ASSIGNMENT_GROUPS, problems.is_empty(), || {
        problems.join("; ")
    })
}

/// Why the value of a decomposition-only key cannot be read, or `None`.
fn decomposition_value_problem(key: &str, v: &Value) -> Option<String> {
    let flag_or = |fields: &[(&str, Want, bool)]| match v {
        Value::Bool(_) => None,
        _ => strict_object_problem(key, v, fields),
    };
    match key {
        SKILL_SHAPE_EXCLUSIVE => flag_or(&[("expect", Want::Str, false)]).or_else(|| {
            v.get("expect")
                .and_then(Value::as_str)
                .filter(|e| !matches!(*e, "flat" | "tree"))
                .map(|e| format!("`{key}.expect` must be \"flat\" or \"tree\", found {e:?}"))
        }),
        SKILL_TEXT_LENGTHS => strict_object_problem(
            key,
            v,
            &[
                ("name", Want::Range, false),
                ("description", Want::Range, false),
            ],
        ),
        SKILL_NAMES_UNIQUE | SKILL_KEYS_NO_MAIN => want_problem(key, v, Want::Bool),
        SKILL_NAME_NO_VERB_PREFIX => flag_or(&[("forbidden_prefixes", Want::StrList, false)]),
        SKILL_KEYS_PRESERVED => strict_object_problem(
            key,
            v,
            &[
                ("keep", Want::StrList, true),
                ("drop_ok", Want::StrList, false),
                ("gone", Want::StrList, false),
            ],
        )
        .or_else(|| preserved_lists_overlap(key, v)),
        RECORD_ASSIGNMENTS_COMPLETE => {
            strict_object_problem(key, v, &[("records", Want::UIntList, true)])
        }
        RECORD_ASSIGNMENT_GROUPS => strict_object_problem(
            key,
            v,
            &[
                ("same_skill", Want::UIntPairs, false),
                ("different_skill", Want::UIntPairs, false),
            ],
        ),
        _ => None,
    }
}

/// Why the value of a `skill_stability` spec cannot be read.
#[must_use]
pub fn stability_value_problem(v: &Value) -> Option<String> {
    strict_object_problem(
        SKILL_STABILITY,
        v,
        &[
            ("skills_delta_max", Want::UInt, false),
            ("same_structure", Want::Bool, false),
        ],
    )
}

pub const SKILL_STABILITY: &str = "skill_stability";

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
        SKILL_STABILITY => stability_value_problem(v),
        _ => decomposition_value_problem(key, v),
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

    fn out(structure: &str, skills: &[(&str, &str)]) -> Value {
        json!({"structure": structure, "skills": skills.iter()
            .map(|(k, n)| json!({"key": k, "name": n, "description": "d"})).collect::<Vec<_>>()})
    }

    #[test]
    fn the_shape_is_exclusive_and_can_be_pinned() {
        let flat = out("flat", &[("a", "A")]);
        assert_eq!(
            skill_shape_exclusive(&json!(true), &flat).status,
            Status::Pass
        );
        assert_eq!(
            skill_shape_exclusive(&json!({"expect": "tree"}), &flat).status,
            Status::Fail
        );
        let mut both = flat.clone();
        both["branches"] = json!([{"key": "b", "name": "B", "skills": []}]);
        assert_eq!(
            skill_shape_exclusive(&json!(true), &both).status,
            Status::Fail
        );
        assert_eq!(
            skill_shape_exclusive(&json!(true), &json!({"skills": []})).status,
            Status::Fail
        );
    }

    #[test]
    fn lengths_names_and_verbs_are_checked_on_the_trimmed_normalised_text() {
        let long = "x".repeat(81);
        let o = out("flat", &[("a", &long)]);
        let spec = json!({"name": [1, 80], "description": [1, 300]});
        assert_eq!(skill_text_lengths(&spec, &o).status, Status::Fail);
        let o = out("flat", &[("a", "Più forte!"), ("b", "piu  forte")]);
        assert_eq!(skill_names_unique(&o).status, Status::Fail);
        let o = out(
            "flat",
            &[("a", "Capire il borrow"), ("b", "Leggere un errore")],
        );
        assert_eq!(
            skill_name_no_verb_prefix(&json!(true), &o, "it").status,
            Status::Fail
        );
        // One list for every content language.
        assert_eq!(
            skill_name_no_verb_prefix(&json!(true), &o, "en").status,
            Status::Fail
        );
        let clean = out("flat", &[("a", "Leggere un errore")]);
        assert_eq!(
            skill_name_no_verb_prefix(&json!(true), &clean, "en").status,
            Status::Pass
        );
        let spec = json!({"forbidden_prefixes": ["leggere"]});
        assert_eq!(
            skill_name_no_verb_prefix(&spec, &o, "en").status,
            Status::Fail
        );
    }

    #[test]
    fn main_is_reserved_and_dropped_keys_must_not_change_role() {
        assert_eq!(
            skill_keys_no_main(&out("flat", &[("main", "A")])).status,
            Status::Fail
        );
        let previous =
            std::collections::HashMap::from([("old".to_owned(), false), ("k".to_owned(), false)]);
        let spec = json!({"keep": ["k"], "drop_ok": ["old"]});
        let ok = out("flat", &[("k", "K")]);
        assert_eq!(
            skill_keys_preserved(&spec, &ok, &previous).status,
            Status::Pass
        );
        let missing = out("flat", &[("z", "Z")]);
        assert_eq!(
            skill_keys_preserved(&spec, &missing, &previous).status,
            Status::Fail
        );
        let reused = json!({"structure": "tree", "branches": [
            {"key": "old", "name": "O", "skills": [{"key": "k", "name": "K", "description": "d"}]}]});
        assert_eq!(
            skill_keys_preserved(&spec, &reused, &previous).status,
            Status::Fail
        );
    }

    #[test]
    fn a_gone_key_must_not_appear_in_any_role() {
        let previous = std::collections::HashMap::from([
            ("k".to_owned(), false),
            ("merged".to_owned(), false),
        ]);
        let spec = json!({"keep": ["k"], "gone": ["merged"]});
        let ok = out("flat", &[("k", "K"), ("fresh", "F")]);
        assert_eq!(
            skill_keys_preserved(&spec, &ok, &previous).status,
            Status::Pass
        );
        let as_skill = out("flat", &[("k", "K"), ("merged", "M")]);
        let check = skill_keys_preserved(&spec, &as_skill, &previous);
        assert_eq!(check.status, Status::Fail);
        assert!(
            check.detail.contains("`merged` must be gone"),
            "{}",
            check.detail
        );
        let as_branch = json!({"structure": "tree", "branches": [
            {"key": "merged", "name": "M", "skills": [{"key": "k", "name": "K", "description": "d"}]}]});
        assert_eq!(
            skill_keys_preserved(&spec, &as_branch, &previous).status,
            Status::Fail
        );
        assert!(value_problem(SKILL_KEYS_PRESERVED, &json!({"keep": [], "gone": "x"})).is_some());
        assert!(value_problem(SKILL_KEYS_PRESERVED, &json!({"keep": [], "gone": ["x"]})).is_none());
        assert!(
            value_problem(SKILL_KEYS_PRESERVED, &json!({"keep": ["x"], "gone": ["x"]})).is_some()
        );
        assert!(
            value_problem(
                SKILL_KEYS_PRESERVED,
                &json!({"keep": [], "drop_ok": ["y"], "gone": ["y"]})
            )
            .is_some()
        );
    }

    #[test]
    fn assignments_must_be_complete_and_respect_the_groups() {
        let mut o = out("flat", &[("a", "A"), ("b", "B")]);
        o["record_assignments"] =
            json!([{"record_id": 1, "skill_key": "a"}, {"record_id": 2, "skill_key": "a"}]);
        let all = json!({"records": [1, 2]});
        assert_eq!(record_assignments_complete(&all, &o).status, Status::Pass);
        assert_eq!(
            record_assignments_complete(&json!({"records": [1, 2, 3]}), &o).status,
            Status::Fail
        );
        assert_eq!(
            record_assignments_complete(&json!({"records": [1]}), &o).status,
            Status::Fail
        );
        o["record_assignments"][1] = json!({"record_id": 1, "skill_key": "a"});
        assert_eq!(record_assignments_complete(&all, &o).status, Status::Fail);
        o["record_assignments"][1] = json!({"record_id": 2, "skill_key": "nope"});
        assert_eq!(record_assignments_complete(&all, &o).status, Status::Fail);
        o["record_assignments"][1] = json!({"record_id": 2, "skill_key": "b"});
        let same = json!({"same_skill": [[1, 2]], "different_skill": []});
        let different = json!({"same_skill": [], "different_skill": [[1, 2]]});
        assert_eq!(record_assignment_groups(&same, &o).status, Status::Fail);
        assert_eq!(
            record_assignment_groups(&different, &o).status,
            Status::Pass
        );
    }
}
