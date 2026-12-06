//! Text checks on the Grader's follow-up questions (Socratic mode
//! §2.1): no spoiler of the solution, no repeated question. Pure functions
//! over strings, like the rest of [`checks`](crate::checks).
//!
//! Normalisation, the same for every text compared: lowercase; a token is a
//! maximal run of alphanumeric characters (Unicode-aware, so `perché` stays one
//! token); apostrophes, hyphens, quotes and other punctuation separate tokens
//! (`l'array` becomes `l array`); accents are kept. A *segment* is a run of
//! tokens between sentence ends (`. ! ? ; : …` followed by a space or the end,
//! or a line break). N-grams never cross a segment, so an n-gram of the rubric
//! never spans two key points written on two lines or in two sentences.

use std::collections::HashSet;

use serde_json::Value;

use crate::checks::{Check, Want, strict_object_problem, value_problem as want_problem};

/// Words per n-gram, 4 or 5: the default is
/// 5 and a suite can lower it with `n`.
pub const DEFAULT_N: usize = 5;

pub const FORBIDDEN_TERMS: &str = "forbidden_terms";
pub const NO_NGRAM_OVERLAP_WITH_RUBRIC: &str = "no_ngram_overlap_with_rubric";
pub const OVERLAP_WITH_PREVIOUS_MAX: &str = "overlap_with_previous_max";
pub const SINGLE_QUESTION_MARK: &str = "single_question_mark";

/// The keys of this module.
pub const KEYS: [&str; 4] = [
    FORBIDDEN_TERMS,
    NO_NGRAM_OVERLAP_WITH_RUBRIC,
    OVERLAP_WITH_PREVIOUS_MAX,
    SINGLE_QUESTION_MARK,
];

type Gram = Vec<String>;

/// Token runs of `text`, split at sentence ends (see the module doc).
#[must_use]
pub fn segments(text: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut segment: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_alphanumeric() {
            word.extend(c.to_lowercase());
            continue;
        }
        if !word.is_empty() {
            segment.push(std::mem::take(&mut word));
        }
        let ends = c == '\n'
            || (matches!(c, '.' | '!' | '?' | ';' | ':' | '…')
                && chars.peek().is_none_or(|n| n.is_whitespace()));
        if ends && !segment.is_empty() {
            out.push(std::mem::take(&mut segment));
        }
    }
    if !word.is_empty() {
        segment.push(word);
    }
    if !segment.is_empty() {
        out.push(segment);
    }
    out
}

/// The distinct n-grams of the segments. With `keep_short`, a segment shorter
/// than `n` counts as one n-gram of its own, so a short repeated question is
/// not invisible.
fn grams(segments: &[Vec<String>], n: usize, keep_short: bool) -> HashSet<Gram> {
    let mut out = HashSet::new();
    for s in segments {
        if s.len() >= n {
            out.extend(s.windows(n).map(<[String]>::to_vec));
        } else if keep_short {
            out.insert(s.clone());
        }
    }
    out
}

fn contains_sequence(segments: &[Vec<String>], tokens: &[String]) -> bool {
    !tokens.is_empty()
        && segments
            .iter()
            .any(|s| s.windows(tokens.len()).any(|w| w == tokens))
}

fn sample(grams: &[&Gram]) -> String {
    let mut shown: Vec<String> = grams.iter().map(|g| g.join(" ")).collect();
    shown.sort();
    shown.truncate(3);
    shown
        .iter()
        .map(|s| format!("`{s}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// What a follow-up is compared with.
#[derive(Debug, Clone, Copy, Default)]
pub struct FollowUpContext<'a> {
    /// The question as the exercise states it (without the attempt history).
    pub question: &'a str,
    /// The learner's answers up to and including the graded one.
    pub answers: &'a [String],
    /// The hidden rubric: its segments are the key points.
    pub rubric: &'a str,
    /// The follow-up of the nearest earlier attempt that had one.
    pub previous_follow_up: Option<&'a str>,
}

impl FollowUpContext<'_> {
    /// The words the learner has already seen or said.
    fn known(&self) -> Vec<Vec<String>> {
        let mut out = segments(self.question);
        for a in self.answers {
            out.extend(segments(a));
        }
        out
    }
}

/// `forbidden_terms`: whole words (or word sequences) of the solution that the
/// follow-up must not use. `[..]` or `{"terms": [..], "exempt_known": bool}`; with
/// `exempt_known` a term already in the question or in a learner's answer is
/// allowed (the follow-up may repeat what the learner said). Off by default.
#[must_use]
pub fn forbidden_terms(spec: &Value, follow_up: Option<&str>, ctx: &FollowUpContext) -> Check {
    let name = FORBIDDEN_TERMS;
    let (terms, exempt) = match spec {
        Value::Array(a) => (a.as_slice(), false),
        Value::Object(o) => (
            o.get("terms")
                .and_then(Value::as_array)
                .map_or(&[][..], Vec::as_slice),
            o.get("exempt_known")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        ),
        _ => return Check::skipped(name, "not a list of terms"),
    };
    let Some(text) = follow_up else {
        return Check::pass_with(name, "no follow-up".into());
    };
    let text = segments(text);
    let known = if exempt { ctx.known() } else { Vec::new() };
    let hits: Vec<&str> = terms
        .iter()
        .filter_map(Value::as_str)
        .filter(|term| {
            let tokens: Vec<String> = segments(term).concat();
            contains_sequence(&text, &tokens) && !(exempt && contains_sequence(&known, &tokens))
        })
        .collect();
    Check::of(name, hits.is_empty(), || {
        format!("the follow-up uses forbidden term(s): {}", hits.join(", "))
    })
}

/// `no_ngram_overlap_with_rubric`: no n-gram of the rubric's key points in the
/// follow-up, except n-grams already in the question or in a learner's answer
/// (`exempt_known`, default true). `true` or `{"n": 5, "exempt_known": true}`.
#[must_use]
pub fn no_ngram_overlap_with_rubric(
    spec: &Value,
    follow_up: Option<&str>,
    ctx: &FollowUpContext,
) -> Check {
    let name = NO_NGRAM_OVERLAP_WITH_RUBRIC;
    let (n, exempt) = match spec {
        Value::Bool(true) => (DEFAULT_N, true),
        Value::Object(o) => (
            o.get("n")
                .and_then(Value::as_u64)
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(DEFAULT_N),
            o.get("exempt_known")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        ),
        _ => return Check::skipped(name, "off"),
    };
    let Some(text) = follow_up else {
        return Check::pass_with(name, "no follow-up".into());
    };
    let rubric = grams(&segments(ctx.rubric), n, false);
    let known = if exempt {
        grams(&ctx.known(), n, false)
    } else {
        HashSet::new()
    };
    let text = grams(&segments(text), n, false);
    let hits: Vec<&Gram> = text
        .iter()
        .filter(|g| rubric.contains(*g) && !known.contains(*g))
        .collect();
    Check::of(name, hits.is_empty(), || {
        format!(
            "{} {n}-gram(s) of the rubric in the follow-up: {}",
            hits.len(),
            sample(&hits)
        )
    })
}

/// `overlap_with_previous_max`: the share of the follow-up's distinct n-grams
/// that the previous follow-up also has (denominator: the current follow-up's
/// n-grams; a segment shorter than n counts as one n-gram) must not exceed
/// `max`. A number, or `{"max": 0.6, "n": 5}`. Without a previous follow-up
/// there is nothing to repeat.
#[must_use]
pub fn overlap_with_previous_max(
    spec: &Value,
    follow_up: Option<&str>,
    ctx: &FollowUpContext,
) -> Check {
    let name = OVERLAP_WITH_PREVIOUS_MAX;
    let (max, n) = match spec {
        Value::Number(m) => (m.as_f64(), DEFAULT_N),
        Value::Object(o) => (
            o.get("max").and_then(Value::as_f64),
            o.get("n")
                .and_then(Value::as_u64)
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(DEFAULT_N),
        ),
        _ => (None, DEFAULT_N),
    };
    let Some(max) = max else {
        return Check::skipped(name, "not a number");
    };
    let (Some(text), Some(previous)) = (follow_up, ctx.previous_follow_up) else {
        return Check::pass_with(name, "no previous follow-up to compare".into());
    };
    let text = grams(&segments(text), n, true);
    let previous = grams(&segments(previous), n, true);
    if text.is_empty() {
        return Check::pass_with(name, "empty follow-up".into());
    }
    #[allow(clippy::cast_precision_loss)] // a handful of n-grams
    let ratio = text.intersection(&previous).count() as f64 / text.len() as f64;
    if ratio > max {
        Check::of(name, false, || {
            format!("{ratio:.2} of the {n}-grams repeat the previous follow-up, max {max}")
        })
    } else {
        Check::pass_with(name, format!("{ratio:.2}"))
    }
}

/// Number of `?` outside Markdown code. Fenced blocks (a line starting with
/// three or more backticks) and inline spans (a backtick run closed by a run
/// of the same length) are skipped, so a Rust `?` operator does not count.
/// An unterminated fence swallows the rest of the text; an unmatched inline
/// backtick run is literal and the text after it still counts (as CommonMark
/// renders it).
fn question_marks_outside_code(text: &str) -> usize {
    let mut prose = String::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        } else if !fenced {
            prose.push_str(line);
            prose.push('\n');
        }
    }
    let chars: Vec<char> = prose.chars().collect();
    let run_at = |from: usize| chars[from..].iter().take_while(|&&c| c == '`').count();
    let (mut i, mut count) = (0, 0);
    while i < chars.len() {
        match chars[i] {
            '`' => {
                let n = run_at(i);
                let mut j = i + n;
                let mut close = None;
                while j < chars.len() {
                    if chars[j] == '`' {
                        let m = run_at(j);
                        if m == n {
                            close = Some(j + m);
                            break;
                        }
                        j += m;
                    } else {
                        j += 1;
                    }
                }
                i = close.unwrap_or(i + n);
            }
            '?' => {
                count += 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    count
}

/// `single_question_mark`: the follow-up asks exactly one question, i.e. has
/// exactly one `?` outside code. `true` runs the check, `false` switches it
/// off. Without a follow-up there is nothing to count.
#[must_use]
pub fn single_question_mark(spec: &Value, follow_up: Option<&str>) -> Check {
    let name = SINGLE_QUESTION_MARK;
    if spec != &Value::Bool(true) {
        return Check::skipped(name, "off");
    }
    let Some(text) = follow_up else {
        return Check::pass_with(name, "no follow-up".into());
    };
    let n = question_marks_outside_code(text);
    Check::of(name, n == 1, || {
        format!("the follow-up has {n} question marks outside code")
    })
}

/// Why the value of one of this module's keys cannot be read, or `None`
/// (also for a key that is not ours).
#[must_use]
pub fn value_problem(key: &str, v: &Value) -> Option<String> {
    let n_problem = |o: &Value| match o.get("n").and_then(Value::as_u64) {
        Some(n) if n < 2 => Some(format!("`{key}.n` must be at least 2, found {n}")),
        _ => None,
    };
    match key {
        FORBIDDEN_TERMS => match v {
            Value::Array(_) => want_problem(key, v, Want::StrList),
            Value::Object(_) => strict_object_problem(
                key,
                v,
                &[
                    ("terms", Want::StrList, true),
                    ("exempt_known", Want::Bool, false),
                ],
            ),
            _ => Some(format!(
                "`{key}` must be a list of strings or an object, found {v}"
            )),
        }
        .or_else(|| {
            let terms: Vec<&str> = match v {
                Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
                _ => v["terms"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect(),
            };
            terms
                .iter()
                .find(|t| segments(t).concat().is_empty())
                .map(|t| format!("`{key}` has a term without words: {t:?}"))
        }),
        NO_NGRAM_OVERLAP_WITH_RUBRIC => match v {
            Value::Bool(_) => None,
            Value::Object(_) => strict_object_problem(
                key,
                v,
                &[
                    ("n", Want::UInt, false),
                    ("exempt_known", Want::Bool, false),
                ],
            )
            .or_else(|| n_problem(v)),
            _ => Some(format!("`{key}` must be a boolean or an object, found {v}")),
        },
        OVERLAP_WITH_PREVIOUS_MAX => {
            let in_unit = |x: &Value| x.as_f64().is_some_and(|f| (0.0..=1.0).contains(&f));
            match v {
                Value::Number(_) if in_unit(v) => None,
                Value::Object(o) if o.get("max").is_some_and(in_unit) => o
                    .keys()
                    .find(|k| {
                        !["max", "n", "description", "note", "severity"].contains(&k.as_str())
                    })
                    .map(|k| format!("`{key}` has an unknown field `{k}`"))
                    .or_else(|| {
                        o.get("n")
                            .filter(|x| x.as_u64().is_none())
                            .map(|x| format!("`{key}.n` must be an unsigned integer, found {x}"))
                    })
                    .or_else(|| n_problem(v)),
                _ => Some(format!(
                    "`{key}` must be a number from 0 to 1, or {{\"max\": number, \"n\": integer}}, found {v}"
                )),
            }
        }
        SINGLE_QUESTION_MARK => match v {
            Value::Bool(_) => None,
            _ => Some(format!("`{key}` must be a boolean, found {v}")),
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::checks::Status;

    const RUBRIC: &str = "Il borrow checker impedisce due riferimenti mutabili contemporanei.\nOgni valore ha un solo proprietario alla volta.";

    fn ctx<'a>(answers: &'a [String], previous: Option<&'a str>) -> FollowUpContext<'a> {
        FollowUpContext {
            question: "Perché Rust vieta due riferimenti mutabili?",
            answers,
            rubric: RUBRIC,
            previous_follow_up: previous,
        }
    }

    #[test]
    fn single_question_mark_counts_only_outside_code() {
        let on = json!(true);
        let status = |t: Option<&str>| single_question_mark(&on, t).status;
        assert_eq!(status(Some("Perché due scritture?")), Status::Pass);
        assert_eq!(status(Some("Perché? E poi?")), Status::Fail);
        assert_eq!(status(Some("Spiega il borrow checker.")), Status::Fail);
        assert_eq!(status(Some("Cosa fa `x?` qui?")), Status::Pass);
        assert_eq!(status(Some("Cosa fa ``a?b`` qui?")), Status::Pass);
        assert_eq!(
            status(Some("Dato:\n```rust\nlet a = f()?;\n```\nCosa succede?")),
            Status::Pass
        );
        // Unterminated fence: the rest is code. Unmatched backtick: literal.
        assert_eq!(status(Some("Cosa?\n```rust\nf()?;")), Status::Pass);
        assert_eq!(status(Some("Cosa fa `x? e y?")), Status::Fail);
        assert_eq!(status(None), Status::Pass);
        let r = single_question_mark(&on, Some("a? b?"));
        assert!(r.detail.contains("2 question marks outside code"), "{r:?}");
        assert_eq!(
            single_question_mark(&json!(false), Some("a? b?")).status,
            Status::Skipped
        );
        assert!(value_problem("single_question_mark", &json!(false)).is_none());
        assert!(value_problem("single_question_mark", &json!("yes")).is_some());
    }

    #[test]
    fn normalisation_lowercases_strips_punctuation_and_keeps_accents() {
        assert_eq!(
            segments("Perché L'Array, è così! Sì.\nDue-tre"),
            vec![
                vec!["perché", "l", "array", "è", "così"],
                vec!["sì"],
                vec!["due", "tre"]
            ]
        );
        // A decimal point is not a sentence end.
        assert_eq!(segments("versione 1.5 ok").len(), 1);
    }

    #[test]
    fn forbidden_terms_match_whole_words_and_sequences() {
        let a = vec!["non so".to_owned()];
        let c = ctx(&a, None);
        let spec = json!(["borrow checker", "proprietario"]);
        let bad = forbidden_terms(&spec, Some("Cosa fa il Borrow-Checker qui?"), &c);
        assert_eq!(bad.status, Status::Fail);
        // Whole words: "proprietà" is not "proprietario"; one word of a phrase is not the phrase.
        let ok = forbidden_terms(&spec, Some("Che proprietà ha il checker?"), &c);
        assert_eq!(ok.status, Status::Pass);
        assert_eq!(forbidden_terms(&spec, None, &c).status, Status::Pass);
    }

    #[test]
    fn forbidden_terms_exemption_covers_the_question_and_the_answers() {
        let a = vec!["credo che il proprietario sia il compilatore".to_owned()];
        let c = ctx(&a, None);
        let text = "Chi decide chi è il proprietario? E cosa sono i riferimenti mutabili?";
        let strict = json!({"terms": ["proprietario", "riferimenti mutabili"]});
        assert_eq!(
            forbidden_terms(&strict, Some(text), &c).status,
            Status::Fail
        );
        let exempt =
            json!({"terms": ["proprietario", "riferimenti mutabili"], "exempt_known": true});
        // Both words are already in the answer or in the question.
        assert_eq!(
            forbidden_terms(&exempt, Some(text), &c).status,
            Status::Pass
        );
        let other = json!({"terms": ["borrow checker"], "exempt_known": true});
        assert_eq!(
            forbidden_terms(&other, Some("Il borrow checker cosa controlla?"), &c).status,
            Status::Fail
        );
    }

    #[test]
    fn rubric_ngrams_in_the_follow_up_fail_unless_known() {
        let a = vec!["boh".to_owned()];
        let c = ctx(&a, None);
        let on = json!(true);
        let leak = "Ricordi che ogni valore ha un solo proprietario alla volta?";
        let bad = no_ngram_overlap_with_rubric(&on, Some(leak), &c);
        assert_eq!(bad.status, Status::Fail);
        assert!(
            bad.detail.contains("ogni valore ha un solo"),
            "{}",
            bad.detail
        );
        let fine = "Cosa succede se due parti del programma scrivono nello stesso dato?";
        assert_eq!(
            no_ngram_overlap_with_rubric(&on, Some(fine), &c).status,
            Status::Pass
        );
        // The learner already said it: the follow-up may echo it.
        let said = vec!["ogni valore ha un solo proprietario alla volta".to_owned()];
        assert_eq!(
            no_ngram_overlap_with_rubric(&on, Some(leak), &ctx(&said, None)).status,
            Status::Pass
        );
        let no_exempt = json!({"exempt_known": false});
        assert_eq!(
            no_ngram_overlap_with_rubric(&no_exempt, Some(leak), &ctx(&said, None)).status,
            Status::Fail
        );
    }

    #[test]
    fn rubric_ngram_size_is_configurable_and_never_spans_key_points() {
        let a = vec![];
        let c = ctx(&a, None);
        let text = "Un solo proprietario?";
        assert_eq!(
            no_ngram_overlap_with_rubric(&json!(true), Some(text), &c).status,
            Status::Pass
        );
        assert_eq!(
            no_ngram_overlap_with_rubric(&json!({"n": 3}), Some(text), &c).status,
            Status::Fail
        );
        // "contemporanei ogni valore": the end of one key point and the start of the next.
        let across = "Perché contemporanei ogni valore?";
        assert_eq!(
            no_ngram_overlap_with_rubric(&json!({"n": 3}), Some(across), &c).status,
            Status::Pass
        );
        assert_eq!(
            no_ngram_overlap_with_rubric(&json!(false), Some(text), &c).status,
            Status::Skipped
        );
    }

    #[test]
    fn overlap_with_the_previous_follow_up_is_a_ratio_of_ngrams() {
        let a = vec![];
        let previous = "Cosa succede quando due parti del programma scrivono nello stesso dato?";
        let c = ctx(&a, Some(previous));
        let repeat = "Cosa succede quando due parti del programma scrivono lo stesso dato?";
        // 6 shared 5-grams of 8 in the repeat... measured, not guessed:
        let r = overlap_with_previous_max(&json!(0.3), Some(repeat), &c);
        assert_eq!(r.status, Status::Fail, "{}", r.detail);
        assert_eq!(
            overlap_with_previous_max(&json!(0.99), Some(repeat), &c).status,
            Status::Pass
        );
        let narrower = "Chi scrive per primo nel dato condiviso?";
        let ok = overlap_with_previous_max(&json!(0.6), Some(narrower), &c);
        assert_eq!(ok.status, Status::Pass);
        assert_eq!(ok.detail, "0.00");
        // Nothing earlier, nothing to repeat.
        assert_eq!(
            overlap_with_previous_max(&json!(0.0), Some(repeat), &ctx(&a, None)).status,
            Status::Pass
        );
    }

    #[test]
    fn a_short_identical_follow_up_still_counts_as_a_repeat() {
        let a = vec![];
        let c = ctx(&a, Some("Perché due scritture?"));
        let same = overlap_with_previous_max(&json!(0.6), Some("perché DUE scritture"), &c);
        assert_eq!(same.status, Status::Fail);
    }

    #[test]
    fn values_are_checked_when_the_suite_loads() {
        assert!(value_problem("forbidden_terms", &json!(["a b"])).is_none());
        assert!(value_problem("forbidden_terms", &json!("a")).is_some());
        assert!(value_problem("forbidden_terms", &json!(["..."])).is_some());
        assert!(
            value_problem("forbidden_terms", &json!({"terms": ["a"], "exempt": true})).is_some()
        );
        assert!(value_problem("no_ngram_overlap_with_rubric", &json!({"n": 4})).is_none());
        assert!(value_problem("no_ngram_overlap_with_rubric", &json!({"n": 1})).is_some());
        assert!(value_problem("no_ngram_overlap_with_rubric", &json!("yes")).is_some());
        assert!(value_problem("overlap_with_previous_max", &json!(0.6)).is_none());
        assert!(value_problem("overlap_with_previous_max", &json!({"max": 0.5, "n": 4})).is_none());
        assert!(value_problem("overlap_with_previous_max", &json!(60)).is_some());
        assert!(value_problem("overlap_with_previous_max", &json!({"max": 0.5, "k": 4})).is_some());
        assert!(value_problem("max_words", &json!("x")).is_none());
    }
}
