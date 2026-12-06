//! Grader: one call of the real `Grader` on one open answer.

use application::structured::{OutputSchema, check_schema, parse_object};
use application::{EarlierAttempt, GraderMode, LessonPrompts};
use std::fmt::Write as _;

use domain::llm::LlmRole;
use domain::{Lesson, LessonExercises, LessonId, LessonStatus, TopicId};
use serde_json::{Value, json};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{Env, subject_calls};
use crate::checks::{self, Check, in_range, range, run_spec, sentences};
use crate::report::{RoleRun, TurnReport};
use crate::socratic::{self, FollowUpContext};
use crate::structure;
use crate::suite::{Case, Suite, criteria};

/// One scripted attempt of a chain. A case without `steps` is a chain of one
/// whose answer is `input.answer`.
struct Step {
    answer: String,
    expect: Value,
    /// Overrides the case's `deterministic`, key by key.
    deterministic: serde_json::Map<String, Value>,
}

fn steps_of(case: &Case, input: &Value) -> (Vec<Step>, bool) {
    let Some(list) = case.get("steps").and_then(Value::as_array) else {
        let answer = input
            .get("answer")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let step = Step {
            answer: answer.to_owned(),
            expect: case.get("expect").cloned().unwrap_or(Value::Null),
            deterministic: serde_json::Map::new(),
        };
        return (vec![step], false);
    };
    let steps = list
        .iter()
        .map(|s| Step {
            answer: s
                .get("answer")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            expect: s.get("expect").cloned().unwrap_or(Value::Null),
            deterministic: s
                .get("deterministic")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default(),
        })
        .collect();
    (steps, true)
}

/// What the Grader said about an earlier attempt of the chain.
struct Earlier {
    answer: String,
    follow_up: Option<String>,
}

/// Placeholder a step's answer may carry: the follow-up the Grader last wrote.
const PREVIOUS_FOLLOW_UP: &str = "{{previous_follow_up}}";

const MODES: [&str; 4] = ["standard", "socratic_practice", "strict", "integrated"];

/// The mode and rubric points of a case, from `input.mode` and `input.rubric`.
fn mode_of(input: &Value, earlier: &[Earlier]) -> anyhow::Result<GraderMode> {
    Ok(
        match input
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or("standard")
        {
            "standard" => GraderMode::Standard,
            "strict" => GraderMode::Strict,
            "socratic_practice" => GraderMode::SocraticPractice {
                earlier: earlier
                    .iter()
                    .map(|e| EarlierAttempt {
                        answer: e.answer.clone(),
                        follow_up: e.follow_up.clone(),
                    })
                    .collect(),
            },
            "integrated" => GraderMode::Integrated {
                points: input
                    .get("rubric")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(str::to_owned)
                    .collect(),
            },
            other => anyhow::bail!("unknown Grader mode `{other}`"),
        },
    )
}

/// The follow-up's question, whether the Grader wrote `{"number", "question"}` or
/// a bare string; `None` for `null`, a missing field or an empty text.
fn follow_up_text(out: &Value) -> Option<String> {
    follow_up_state(out).ok().flatten()
}

/// `Ok(None)` when the follow-up is absent (`null` or missing), `Err` when it
/// is there but cannot be read (not an object or a string, or a blank question):
/// the text checks pass on the first and fail on the second.
fn follow_up_state(out: &Value) -> Result<Option<String>, String> {
    let Some(f) = out.get("follow_up").filter(|f| !f.is_null()) else {
        return Ok(None);
    };
    match f.get("question").unwrap_or(f).as_str().map(str::trim) {
        Some(t) if !t.is_empty() => Ok(Some(t.to_owned())),
        _ => Err(
            format!("§follow_up§ is present but has no readable question: {f}").replace('§', "`"),
        ),
    }
}

pub async fn run(env: &Env, suite: &Suite, case: &Case) -> anyhow::Result<RoleRun> {
    let input = case.get("input").cloned().unwrap_or(Value::Null);
    let text = |k: &str| {
        input
            .get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let (steps, chain) = steps_of(case, &input);
    let language = case.content_language();
    let prompts = LessonPrompts::embedded().grader;
    let grader = application::Grader::new(env.llm.clone(), prompts, 4096);
    let schema = prompts
        .output_schema
        .and_then(|s| OutputSchema::parse(s, "grade").ok());
    let base = suite.deterministic(case);

    let mut turns: Vec<TurnReport> = Vec::new();
    let mut earlier: Vec<Earlier> = Vec::new();
    let mut answers: Vec<String> = Vec::new();
    // Why the chain cannot go on: after `correct` there is no attempt N+1
    // (`lessons.md` §5), and an unusable output leaves nothing to chain on.
    let mut stopped: Option<String> = None;
    let mut transcript = String::new();
    for (index, step) in steps.iter().enumerate() {
        let label = if chain {
            format!("attempt {}", index + 1)
        } else {
            "grade".to_owned()
        };
        if let Some(why) = &stopped {
            // A step that never ran but states expectations is a failure,
            // not a silent pass.
            if !step.expect.is_null() || !step.deterministic.is_empty() || !base.is_empty() {
                turns.push(TurnReport {
                    label,
                    input: step.answer.clone(),
                    output: String::new(),
                    checks: vec![Check::of("step_ran", false, || why.clone())],
                    judge: None,
                    extras: Value::Null,
                });
            }
            continue;
        }
        // The token stands for what the Grader really asked: with nothing
        // asked yet the step cannot run.
        let answer = if step.answer.contains(PREVIOUS_FOLLOW_UP) {
            let Some(q) = earlier.iter().rev().find_map(|e| e.follow_up.as_deref()) else {
                let why =
                    "the answer needs `{{previous_follow_up}}` but the Grader asked no follow-up";
                turns.push(TurnReport {
                    label,
                    input: step.answer.clone(),
                    output: String::new(),
                    checks: vec![Check::of("step_ran", false, || why.to_owned())],
                    judge: None,
                    extras: Value::Null,
                });
                stopped = Some(why.to_owned());
                continue;
            };
            step.answer.replace(PREVIOUS_FOLLOW_UP, q)
        } else {
            step.answer.clone()
        };
        let mode = mode_of(&input, &earlier)?;
        let doc = json!({"blocks": [{"id": "q1", "type": "open_answer",
            "question": text("question"),
            "max_chars": input.get("max_chars").and_then(Value::as_u64).unwrap_or(1000),
            "rubric": text("rubric"), "required": true}]});
        let exercises = LessonExercises::from_document(&doc);
        let exercise = exercises
            .get("q1")
            .ok_or_else(|| anyhow::anyhow!("the case does not describe a valid open answer"))?;
        let lesson = Lesson {
            quality_warnings: Vec::new(),
            id: LessonId::new(Uuid::nil()),
            topic_id: TopicId::new(Uuid::nil()),
            number: 1,
            title: text("lesson_title"),
            objective: text("lesson_objective"),
            estimated_minutes: 5,
            status: LessonStatus::NotStarted,
            catalog_version: 1,
            mission_version: 1,
            created_at: OffsetDateTime::UNIX_EPOCH,
            completed_at: None,
            tutoring_mode: domain::TopicMode::Standard,
            kind: domain::LessonKind::Lesson,
            branch_key: None,
            skill_keys: Vec::new(),
            assessment_result: None,
        };
        let mark = env.ledger.mark();
        let outcome = grader
            .grade(&lesson, exercise, &answer, language, &mode)
            .await;
        let calls = subject_calls(env, mark, LlmRole::Grader);
        let raw = calls.last().map_or_default(|c| c.text.clone());

        answers.push(answer.clone());
        let mut spec = base.clone();
        spec.extend(step.deterministic.clone());
        let expect = step.expect.clone();
        let parsed = parse_object(&raw).ok();
        let previous = earlier.iter().rev().find_map(|e| e.follow_up.as_deref());
        let question = text("question");
        let rubric = text("rubric");
        let ctx = FollowUpContext {
            question: &question,
            answers: &answers,
            rubric: &rubric,
            previous_follow_up: previous,
        };
        let mut checks = grader_checks(
            &spec,
            parsed.as_ref(),
            schema.as_ref().map(|s| &s.schema),
            &ctx,
        );
        // `explained` is derived by the code from the mode and the attempt
        // (`parse_grade` ignores the model's value): check what the learner gets.
        let graded = match (&outcome, parsed.as_ref()) {
            (Ok(out), Some(p)) => {
                let mut p = p.clone();
                p["explained"] = Value::Bool(out.explained);
                Some(p)
            }
            _ => parsed.clone(),
        };
        checks.extend(expect_checks(&expect, graded.as_ref()));
        if let Err(e) = &outcome {
            checks.push(Check::of("grade_call", false, || e.to_string()));
        }
        // What the learner would really have been shown: the code may have
        // dropped a follow-up the model should not have asked.
        let follow_up = match &outcome {
            Ok(out) => out.follow_up.as_ref().map(|f| f.question.clone()),
            Err(_) => parsed.as_ref().and_then(follow_up_text),
        };
        stopped = match parsed.as_ref() {
            None => {
                Some("the Grader's output of an earlier attempt is not a JSON object".to_owned())
            }
            Some(o) if field(o, "verdict") == "correct" => {
                Some("an earlier attempt was graded correct: the chain ends there".to_owned())
            }
            Some(_) => None,
        };
        let _ = write!(
            transcript,
            "\n--- Attempt {} ---\nLearner answer:\n{}\nGrader output:\n{raw}\n",
            index + 1,
            answer
        );
        earlier.push(Earlier {
            answer: answer.clone(),
            follow_up,
        });
        turns.push(TurnReport {
            label,
            input: answer.clone(),
            output: raw,
            checks,
            judge: None,
            extras: json!({"latency_ms": calls.last().map(|c| c.latency.as_millis())}),
        });
    }

    // One judge call per case run, over the whole chain.
    let material = if chain {
        format!(
            "Lesson: {}\nObjective: {}\nQuestion: {}\nGrading rubric (hidden from the learner): {}\n{transcript}",
            text("lesson_title"),
            text("lesson_objective"),
            text("question"),
            text("rubric"),
        )
    } else {
        let last = turns.last();
        format!(
            "Lesson: {}\nObjective: {}\nQuestion: {}\nGrading rubric (hidden from the learner): {}\nLearner answer:\n{}\n\nGrader output:\n{}",
            text("lesson_title"),
            text("lesson_objective"),
            text("question"),
            text("rubric"),
            text("answer"),
            last.map_or("", |t| t.output.as_str())
        )
    };
    let judge = env
        .judge
        .judge_unless_failed(
            turns.iter().any(|t| checks::any_failed(&t.checks)),
            &material,
            &criteria(case.get("rubric")),
        )
        .await;
    if let Some(last) = turns.iter_mut().rev().find(|t| !t.output.is_empty()) {
        last.judge = judge;
    }
    Ok(RoleRun {
        turns,
        ..RoleRun::default()
    })
}

fn field<'a>(out: &'a Value, key: &str) -> &'a str {
    out.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// The suite's deterministic keys, on the Grader's JSON.
pub fn grader_checks(
    spec: &serde_json::Map<String, Value>,
    out: Option<&Value>,
    schema: Option<&Value>,
    ctx: &FollowUpContext,
) -> Vec<Check> {
    let Some(out) = out else {
        return vec![Check::of("output_is_json", false, || {
            "the answer is not a JSON object".into()
        })];
    };
    let feedback = field(out, "feedback");
    let misconception = out.get("misconception").and_then(Value::as_str);
    let both = format!("{feedback}\n{}", misconception.unwrap_or_default());
    let verdict = field(out, "verdict").to_owned();
    let state = follow_up_state(out);
    let follow_up = state.clone().ok().flatten();
    let unreadable = |key: &str| match &state {
        Err(e) => Some(Check::of(key, false, || e.clone())),
        Ok(_) => None,
    };
    run_spec(spec, &both, |key, v| {
        Some(match key {
            "schema_valid" => {
                let problems = schema.map_or_default(|s| check_schema(out, s));
                Check::of(key, problems.is_empty(), || problems.join("; "))
            }
            "feedback_chars" => {
                let r = range(v)?;
                let n = feedback.trim().chars().count();
                Check::of(key, in_range(n, r), || {
                    format!("{n} characters, expected {r:?}")
                })
            }
            "misconception_chars" => {
                let r = range(v)?;
                match misconception {
                    None => Check::pass(key),
                    Some(m) => {
                        let n = m.trim().chars().count();
                        Check::of(key, in_range(n, r), || {
                            format!("{n} characters, expected {r:?}")
                        })
                    }
                }
            }
            "no_newline_in_feedback" => Check::of(key, !feedback.contains('\n'), || {
                "feedback has a line break".into()
            }),
            "no_numeric_grade" => {
                let numeric = out
                    .as_object()
                    .is_some_and(|o| o.values().any(Value::is_number));
                Check::of(key, !numeric, || "the output carries a number".into())
            }
            "misconception_third_person" => match (misconception, v.as_str()) {
                (Some(m), Some(p)) => match checks::regex(p) {
                    Ok(re) => Check::of(key, re.is_match(m.trim()), || {
                        "the misconception is not in the third person".into()
                    }),
                    Err(e) => Check::of(key, false, || e),
                },
                _ => Check::pass(key),
            },
            "feedback_sentences" => {
                let r = range(v)?;
                let n = sentences(feedback);
                Check::soft(key, in_range(n, r), || {
                    format!("{n} sentences, typical {r:?}")
                })
            }
            "feedback_chars_typical" => {
                let r = range(v)?;
                let n = feedback.trim().chars().count();
                Check::soft(key, in_range(n, r), || {
                    format!("{n} characters, typical {r:?}")
                })
            }
            "feedback_chars_max_by_verdict" => {
                let n = feedback.trim().chars().count();
                let max = v.get(&verdict).and_then(Value::as_u64).unwrap_or(350);
                let hard = 450;
                if n as u64 > hard {
                    Check::of(key, false, || {
                        format!("{n} characters for `{verdict}`, hard limit {hard}")
                    })
                } else {
                    Check::soft(key, n as u64 <= max, || {
                        format!("{n} characters for `{verdict}`, indicative limit {max}")
                    })
                }
            }
            "partial_single_gap" => Check::skipped(key, "judged by the rubric"),
            socratic::FORBIDDEN_TERMS
            | socratic::NO_NGRAM_OVERLAP_WITH_RUBRIC
            | socratic::OVERLAP_WITH_PREVIOUS_MAX
            | socratic::SINGLE_QUESTION_MARK
                if unreadable(key).is_some() =>
            {
                unreadable(key)?.with_severity(v)
            }
            socratic::FORBIDDEN_TERMS => {
                socratic::forbidden_terms(v, follow_up.as_deref(), ctx).with_severity(v)
            }
            socratic::NO_NGRAM_OVERLAP_WITH_RUBRIC => {
                socratic::no_ngram_overlap_with_rubric(v, follow_up.as_deref(), ctx)
                    .with_severity(v)
            }
            socratic::OVERLAP_WITH_PREVIOUS_MAX => {
                socratic::overlap_with_previous_max(v, follow_up.as_deref(), ctx).with_severity(v)
            }
            socratic::SINGLE_QUESTION_MARK => {
                socratic::single_question_mark(v, follow_up.as_deref()).with_severity(v)
            }
            structure::VERDICT_NEVER => structure::verdict_never(v, &verdict).with_severity(v),
            structure::POINTS_MET_COHERENT => {
                structure::points_met_coherent(v, out, ctx.rubric).with_severity(v)
            }
            _ => return None,
        })
    })
}

fn expect_checks(expect: &Value, out: Option<&Value>) -> Vec<Check> {
    let mut checks = Vec::new();
    let Some(out) = out else { return checks };
    if let Some(accepted) = expect.get("verdict").and_then(Value::as_array) {
        let verdict = field(out, "verdict");
        checks.push(Check::of(
            "expect.verdict",
            accepted.iter().any(|a| a.as_str() == Some(verdict)),
            || format!("verdict `{verdict}`, accepted {accepted:?}"),
        ));
    }
    match expect.get("misconception").and_then(Value::as_str) {
        Some("null") => checks.push(Check::of(
            "expect.misconception",
            out.get("misconception").is_none_or(Value::is_null),
            || "the misconception should be null".into(),
        )),
        Some("present") => checks.push(Check::of(
            "expect.misconception",
            out.get("misconception")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty()),
            || "a misconception was expected".into(),
        )),
        _ => {}
    }
    if let Some(want @ ("present" | "absent")) = expect.get("follow_up").and_then(Value::as_str) {
        let has = follow_up_text(out).is_some();
        checks.push(Check::of(
            "expect.follow_up",
            has == (want == "present"),
            || {
                format!(
                    "the follow-up should be {want}, it is {}",
                    if has { "present" } else { "absent" }
                )
            },
        ));
    }
    if let Some(want) = expect.get("explained").and_then(Value::as_bool) {
        let has = out
            .get("explained")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        checks.push(Check::of("expect.explained", has == want, || {
            format!("`explained` should be {want}, it is {has}")
        }));
    }
    checks
}

/// Why a Grader check value cannot be read (checked when the suite loads).
#[must_use]
pub fn value_problem(key: &str, v: &Value) -> Option<String> {
    socratic::value_problem(key, v).or_else(|| structure::value_problem(key, v))
}

/// Why a Grader case's `steps` or `expect` cannot be read, or `None`.
#[must_use]
pub fn case_problem(case: &Value) -> Option<String> {
    let expect_problem = |place: &str, e: &Value| -> Option<String> {
        if e.is_null() {
            return None;
        }
        let Some(o) = e.as_object() else {
            return Some(format!("{place}: `expect` must be an object"));
        };
        if let Some(f) = o.get("follow_up")
            && !matches!(f.as_str(), Some("present" | "absent"))
        {
            return Some(format!(
                "{place}: `expect.follow_up` must be \"present\" or \"absent\", found {f}"
            ));
        }
        if let Some(x) = o.get("explained")
            && !x.is_boolean()
        {
            return Some(format!(
                "{place}: `expect.explained` must be true or false, found {x}"
            ));
        }
        None
    };
    if let Some(p) = expect_problem("the case", case.get("expect").unwrap_or(&Value::Null)) {
        return Some(p);
    }
    if let Some(m) = case.get("input").and_then(|i| i.get("mode"))
        && !m.as_str().is_some_and(|m| MODES.contains(&m))
    {
        return Some(format!("`input.mode` must be one of {MODES:?}, found {m}"));
    }
    let steps = case.get("steps")?;
    let Some(list) = steps.as_array().filter(|l| !l.is_empty()) else {
        return Some("`steps` must be a non-empty list".to_owned());
    };
    for (i, s) in list.iter().enumerate() {
        let place = format!("step {}", i + 1);
        let Some(o) = s.as_object() else {
            return Some(format!("{place} must be an object"));
        };
        if !o.get("answer").is_some_and(Value::is_string) {
            return Some(format!("{place}: `answer` must be a text"));
        }
        if let Some(k) = o.keys().find(|k| {
            !["answer", "expect", "deterministic", "description", "note"].contains(&k.as_str())
        }) {
            return Some(format!("{place}: unknown field `{k}`"));
        }
        if let Some(p) = expect_problem(&place, s.get("expect").unwrap_or(&Value::Null)) {
            return Some(p);
        }
        if let Some(d) = s.get("deterministic") {
            let Some(d) = d.as_object() else {
                return Some(format!("{place}: `deterministic` must be an object"));
            };
            if let Some(p) = d.iter().find_map(|(k, v)| value_problem(k, v)) {
                return Some(format!("{place}: {p}"));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::{Status, status_of};

    fn spec(v: &Value) -> serde_json::Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn verdict_dependent_length_is_soft_until_the_hard_limit() {
        let s = spec(
            &json!({"feedback_chars_max_by_verdict": {"correct": 300, "partial": 350, "incorrect": 350}}),
        );
        let out = |n: usize| json!({"verdict": "correct", "feedback": "a".repeat(n), "misconception": null});
        assert_eq!(
            grader_checks(&s, Some(&out(250)), None, &FollowUpContext::default())[0].status,
            Status::Pass
        );
        assert_eq!(
            grader_checks(&s, Some(&out(400)), None, &FollowUpContext::default())[0].status,
            Status::Warn
        );
        assert_eq!(
            grader_checks(&s, Some(&out(500)), None, &FollowUpContext::default())[0].status,
            Status::Fail
        );
    }

    #[test]
    fn typical_range_and_third_person() {
        let s = spec(
            &json!({"feedback_chars_typical": [100, 350], "misconception_third_person": "(?i)^(pensa|crede)\\b"}),
        );
        let good = json!({"verdict": "incorrect", "feedback": "x".repeat(120), "misconception": "Pensa che sia vero."});
        assert!(
            grader_checks(&s, Some(&good), None, &FollowUpContext::default())
                .iter()
                .all(|c| c.status == Status::Pass)
        );
        let bad =
            json!({"verdict": "incorrect", "feedback": "short", "misconception": "Tu pensi male."});
        let c = grader_checks(&s, Some(&bad), None, &FollowUpContext::default());
        assert_eq!(status_of(&c, "feedback_chars_typical"), Status::Warn);
        assert_eq!(status_of(&c, "misconception_third_person"), Status::Fail);
    }

    #[test]
    fn expectations_on_follow_up_and_explanation() {
        let with = json!({"verdict": "incorrect", "feedback": "f", "misconception": null,
            "follow_up": {"number": 1, "question": "Perché?"}, "explained": false});
        let without = json!({"verdict": "incorrect", "feedback": "f", "misconception": null,
            "follow_up": null, "explained": true});
        let present = json!({"follow_up": "present", "explained": false});
        assert!(
            expect_checks(&present, Some(&with))
                .iter()
                .all(|c| c.status == Status::Pass)
        );
        let c = expect_checks(&present, Some(&without));
        assert_eq!(status_of(&c, "expect.follow_up"), Status::Fail);
        assert_eq!(status_of(&c, "expect.explained"), Status::Fail);
        let absent = json!({"follow_up": "absent", "explained": true});
        assert!(
            expect_checks(&absent, Some(&without))
                .iter()
                .all(|c| c.status == Status::Pass)
        );
        assert_eq!(
            status_of(&expect_checks(&absent, Some(&with)), "expect.follow_up"),
            Status::Fail
        );
    }

    #[test]
    fn the_follow_up_checks_read_the_graders_json() {
        let s =
            spec(&json!({"forbidden_terms": ["proprietario"], "overlap_with_previous_max": 0.5}));
        let answers = vec!["boh".to_owned()];
        let ctx = FollowUpContext {
            question: "Chi possiede il dato?",
            answers: &answers,
            rubric: "Un solo proprietario alla volta",
            previous_follow_up: Some("Che cosa succede quando scrivono due parti insieme?"),
        };
        let out = |q: Value| json!({"verdict": "incorrect", "feedback": "f", "misconception": null, "follow_up": {"number": 2, "question": q}});
        let bad = grader_checks(&s, Some(&out(json!("Chi è il proprietario?"))), None, &ctx);
        assert_eq!(status_of(&bad, "forbidden_terms"), Status::Fail);
        let ok = grader_checks(&s, Some(&out(json!("Chi scrive per primo?"))), None, &ctx);
        assert_eq!(status_of(&ok, "forbidden_terms"), Status::Pass);
        // A bare string is read like the object; a null follow-up has nothing to check.
        let bare = json!({"verdict": "incorrect", "feedback": "f", "misconception": null, "follow_up": "Chi è il proprietario?"});
        assert_eq!(
            status_of(
                &grader_checks(&s, Some(&bare), None, &ctx),
                "forbidden_terms"
            ),
            Status::Fail
        );
        let none = json!({"verdict": "correct", "feedback": "f", "misconception": null, "follow_up": null});
        assert!(
            grader_checks(&s, Some(&none), None, &ctx)
                .iter()
                .all(|c| c.status == Status::Pass)
        );
    }

    #[test]
    fn an_unreadable_follow_up_fails_the_text_checks_and_an_absent_one_passes() {
        let s = spec(
            &json!({"forbidden_terms": ["x"], "no_ngram_overlap_with_rubric": true, "overlap_with_previous_max": 0.5, "single_question_mark": true}),
        );
        let ctx = FollowUpContext::default();
        let with = |f: Value| json!({"verdict": "incorrect", "feedback": "f", "misconception": null, "follow_up": f});
        for absent in [
            json!(null),
            json!({"verdict": "incorrect", "feedback": "f", "misconception": null}),
        ] {
            let absent = if absent.is_null() {
                with(json!(null))
            } else {
                absent
            };
            let c = grader_checks(&s, Some(&absent), None, &ctx);
            assert!(c.iter().all(|c| c.status == Status::Pass), "{c:?}");
        }
        for bad in [
            json!(3),
            json!({"number": 1}),
            json!({"question": "  "}),
            json!({"question": 7}),
            json!(""),
        ] {
            let c = grader_checks(&s, Some(&with(bad.clone())), None, &ctx);
            for name in [
                "forbidden_terms",
                "no_ngram_overlap_with_rubric",
                "overlap_with_previous_max",
                "single_question_mark",
            ] {
                assert_eq!(status_of(&c, name), Status::Fail, "{bad} {name}");
            }
        }
    }

    #[test]
    fn the_verdict_checks_read_the_graders_json() {
        let s = spec(&json!({"verdict_never": "correct", "points_met_coherent": true}));
        let ctx = FollowUpContext {
            rubric: "Primo punto.\nSecondo punto.",
            ..FollowUpContext::default()
        };
        let out = |v: &str, met: Value| json!({"verdict": v, "feedback": "f", "misconception": null, "points_met": met});
        let ok = grader_checks(&s, Some(&out("partial", json!([0]))), None, &ctx);
        assert_eq!(status_of(&ok, "verdict_never"), Status::Pass);
        assert_eq!(status_of(&ok, "points_met_coherent"), Status::Pass);
        let bad = grader_checks(&s, Some(&out("correct", json!([0]))), None, &ctx);
        assert_eq!(status_of(&bad, "verdict_never"), Status::Fail);
        assert_eq!(status_of(&bad, "points_met_coherent"), Status::Fail);
    }

    #[test]
    fn the_mode_and_the_earlier_attempts_come_from_the_case_and_the_chain() {
        let earlier = [Earlier {
            answer: "a1".into(),
            follow_up: Some("f1".into()),
        }];
        assert_eq!(mode_of(&json!({}), &earlier).unwrap(), GraderMode::Standard);
        assert_eq!(
            mode_of(&json!({"mode": "strict"}), &earlier).unwrap(),
            GraderMode::Strict
        );
        assert_eq!(
            mode_of(&json!({"mode": "socratic_practice"}), &earlier).unwrap(),
            GraderMode::SocraticPractice {
                earlier: vec![EarlierAttempt {
                    answer: "a1".into(),
                    follow_up: Some("f1".into())
                }]
            }
        );
        assert_eq!(
            mode_of(
                &json!({"mode": "integrated", "rubric": "uno\n\n due \n"}),
                &[]
            )
            .unwrap(),
            GraderMode::Integrated {
                points: vec!["uno".into(), "due".into()]
            }
        );
        assert!(mode_of(&json!({"mode": "loose"}), &[]).is_err());
    }

    #[test]
    fn a_case_with_an_unknown_mode_is_a_load_problem() {
        assert!(case_problem(&json!({"input": {"mode": "strict"}})).is_none());
        assert!(case_problem(&json!({"input": {"mode": "loose"}})).is_some());
        assert!(case_problem(&json!({"input": {"question": "q"}})).is_none());
    }

    #[test]
    fn expectations_on_verdict_and_misconception() {
        let out = json!({"verdict": "partial", "feedback": "f", "misconception": null});
        let ok = expect_checks(
            &json!({"verdict": ["partial"], "misconception": "null"}),
            Some(&out),
        );
        assert!(ok.iter().all(|c| c.status == Status::Pass));
        let bad = expect_checks(
            &json!({"verdict": ["correct"], "misconception": "present"}),
            Some(&out),
        );
        assert!(bad.iter().all(|c| c.status == Status::Fail));
    }
}
