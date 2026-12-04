//! Validates a lesson JSON file against the SDUI catalog v1 contract.
//!
//! Usage: `cargo run -p api --bin validate-lesson -- <file.json> [options]`
//!
//! Prints the issues as a JSON array of `{path, code, message}` on stdout.
//! Exit code: 0 valid, 1 invalid, 2 usage or I/O error. Runs in fixture mode
//! (no Topic context): `resource_id: null` is accepted.
//!
//! Socratic options (contract §11.4), all optional. Without `--skills` the
//! Socratic rules are off and the call is the plain one:
//!
//! * `--skills BRANCH=k1,k2,..`  a branch of the Topic with its skill keys in
//!   position order; repeat for each branch (a flat Topic has one: `main`);
//! * `--kind lesson|diagnostic|branch_assessment|final_assessment` (default `lesson`);
//! * `--mode socratic|standard` (default `socratic`);
//! * `--branch KEY`  the lesson's `branch_key`; required with `--kind diagnostic` and
//!   `--kind branch_assessment`;
//! * `--weakest BRANCH=KEY`  (`final_assessment`) the weakest skill the backend chose for a
//!   branch; repeatable;
//! * `--surprise-skill KEY`  the skill the backend chose for the surprise check.
//!
//! Example (diagnosis of branch `basics`):
//! `validate-lesson diag.json --skills basics=a,b,c --skills advanced=d,e,f --kind diagnostic --branch basics`

use std::process::ExitCode;

use anyhow::{Context, bail};
use domain::{
    LessonIssue, LessonValidator, SkillKey, SocraticBranch, SocraticContext, SocraticLessonKind,
    ValidationContext, ValidatorConfig,
};
use serde_json::Value;

const USAGE: &str = "usage: validate-lesson <file.json> [--skills BRANCH=k1,k2 ...] [--kind K] [--mode socratic|standard] [--branch KEY] [--surprise-skill KEY] [--weakest BRANCH=KEY ...]";

fn key(raw: &str) -> anyhow::Result<SkillKey> {
    SkillKey::parse(raw)
        .map_err(|_| anyhow::anyhow!("'{raw}' is not a valid key ([a-z0-9_]{{1,40}})"))
}

/// The kind name, before the branch (if any) is attached.
fn kind(raw: &str, branch: Option<&SkillKey>) -> anyhow::Result<SocraticLessonKind> {
    let need_branch = || {
        branch
            .cloned()
            .with_context(|| format!("--kind {raw} needs --branch KEY\n{USAGE}"))
    };
    Ok(match raw {
        "lesson" => SocraticLessonKind::Lesson,
        "diagnostic" => SocraticLessonKind::Diagnostic(need_branch()?),
        "branch_assessment" => SocraticLessonKind::BranchAssessment(need_branch()?),
        "final_assessment" => SocraticLessonKind::FinalAssessment,
        other => bail!("unknown --kind '{other}'"),
    })
}

/// Builds the Socratic context from the arguments after the file name, or
/// `None` when no `--skills` was given.
fn socratic_context(args: &[String]) -> anyhow::Result<Option<SocraticContext>> {
    let mut branches = Vec::new();
    let mut kind_name = "lesson".to_owned();
    let mut socratic = true;
    let mut branch_key = None;
    let mut surprise = None;
    let mut weakest = Vec::new();
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let mut value = || {
            it.next()
                .with_context(|| format!("{flag} needs a value\n{USAGE}"))
        };
        match flag.as_str() {
            "--skills" => {
                let v = value()?;
                let (b, list) = v
                    .split_once('=')
                    .with_context(|| format!("--skills expects BRANCH=k1,k2, got '{v}'"))?;
                let skills = list.split(',').map(key).collect::<anyhow::Result<_>>()?;
                branches.push(SocraticBranch {
                    key: key(b)?,
                    skills,
                });
            }
            "--weakest" => {
                let v = value()?;
                let (b, s) = v
                    .split_once('=')
                    .with_context(|| format!("--weakest expects BRANCH=KEY, got '{v}'"))?;
                weakest.push((key(b)?, key(s)?));
            }
            "--kind" => kind_name.clone_from(value()?),
            "--mode" => {
                socratic = match value()?.as_str() {
                    "socratic" => true,
                    "standard" => false,
                    other => bail!("unknown --mode '{other}'"),
                };
            }
            "--branch" => branch_key = Some(key(value()?)?),
            "--surprise-skill" => surprise = Some(key(value()?)?),
            other => bail!("unknown option '{other}'\n{USAGE}"),
        }
    }
    if branches.is_empty() {
        if branch_key.is_some()
            || surprise.is_some()
            || !weakest.is_empty()
            || kind_name != "lesson"
        {
            bail!("--kind, --branch, --weakest and --surprise-skill need at least one --skills");
        }
        return Ok(None);
    }
    let mut ctx = SocraticContext::new(branches, kind(&kind_name, branch_key.as_ref())?, socratic);
    ctx.surprise_check_skill = surprise;
    for (branch, skill) in weakest {
        ctx = ctx.with_weakest_skill(branch, skill);
    }
    Ok(Some(ctx))
}

fn run() -> anyhow::Result<bool> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args.first().context(USAGE)?;
    let socratic = socratic_context(&args[1..])?;
    let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {path}"))?;
    let document: Value =
        serde_json::from_str(&text).with_context(|| format!("{path} is not valid JSON"))?;
    let mut context = ValidationContext::fixture();
    if let Some(s) = socratic {
        context = context.with_socratic(s);
    }
    let validator = LessonValidator::new(ValidatorConfig::default(), context);
    let issues = validator.validate(&document);
    let json: Vec<Value> = issues.iter().map(LessonIssue::to_json).collect();
    println!("{}", serde_json::to_string_pretty(&json)?);
    Ok(issues.is_empty())
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::from(2)
        }
    }
}
