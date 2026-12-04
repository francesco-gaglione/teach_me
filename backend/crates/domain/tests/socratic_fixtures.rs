//! Socratic fixtures (contract §11). They live here, not in
//! `docs/contracts/fixtures/`, because that folder is the tech lead's: a
//! proposal to move them there is in the handover.

use std::fs;
use std::path::{Path, PathBuf};

use domain::{LessonValidator, ValidationContext, ValidatorConfig, client_view};
use serde_json::Value;

fn load(name: &str) -> Value {
    let path: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/socratic")
        .join(name);
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn validate(doc: &Value) -> Vec<domain::LessonIssue> {
    LessonValidator::new(ValidatorConfig::default(), ValidationContext::fixture()).validate(doc)
}

#[test]
fn valid_socratic_fixture_passes() {
    let issues = validate(&load("lesson-socratic.json"));
    assert!(issues.is_empty(), "{issues:#?}");
}

#[test]
fn socratic_fields_reach_the_app_and_the_rubric_does_not() {
    let view = client_view(&load("lesson-socratic.json"));
    let text = view.to_string();
    assert!(!text.contains("\"rubric\""));
    assert!(text.contains("\"prediction\""));
    assert!(text.contains("\"surprise_check\""));
    assert!(text.contains("\"skill\":\"staging_area\""));
}

#[test]
fn wrong_socratic_shapes_are_schema_errors_at_the_field() {
    let mut paths: Vec<_> = validate(&load("invalid-shapes.json"))
        .into_iter()
        .inspect(|i| assert_eq!(i.code.as_str(), "schema", "{i:?}"))
        .map(|i| i.path)
        .collect();
    paths.sort();
    let mut expected = vec![
        "/blocks/1/prompt".to_owned(),
        "/blocks/7/skill".to_owned(),
        "/blocks/14/difficulty".to_owned(),
    ];
    expected.sort();
    assert_eq!(paths, expected);
}
