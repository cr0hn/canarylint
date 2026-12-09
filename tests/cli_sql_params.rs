//! End-to-end: ORG103 ignores values bound as SQL parameters and constants that reach the
//! statement through helper parameters; it still reports interpolated request data.

mod common;

use std::{path::Path, process::Command};

fn agl103(fixture: &str) -> usize {
    agl103_with(fixture, &[])
}

fn agl103_with(fixture: &str, extra: &[&str]) -> usize {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/sql")
        .join(fixture);
    let staged = common::stage(&dir);
    let dir = staged.path();
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--format", "json"])
        .args(extra)
        .arg(dir)
        .output()
        .expect("scan");
    assert!(output.status.code() == Some(0) || output.status.code() == Some(1));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|f| f["rule_id"] == "ORG103")
        .count()
}

#[test]
fn fstring_with_bound_params_and_constant_table_is_clean() {
    assert_eq!(agl103("fstring_params_constant"), 0);
}

#[test]
fn fstring_interpolating_a_plain_parameter_field_is_not_an_entry_point() {
    // A plain function parameter is not an agent entry point (owner decision, 2026-12-08).
    assert_eq!(agl103("fstring_request_field"), 0);
}
#[test]
fn helper_called_only_with_literal_names_is_clean() {
    assert_eq!(agl103("helper_literal_callers"), 0);
}

#[test]
fn same_helper_also_called_with_a_tool_parameter_is_reported() {
    assert_eq!(agl103("helper_tool_caller"), 1);
}

#[test]
fn execute_on_a_non_database_object_is_not_sql() {
    assert_eq!(agl103("non_sql_execute"), 0);
}

#[test]
fn column_names_checked_against_an_allowlist_difference_are_clean() {
    assert_eq!(agl103("allowlist_difference"), 0);
}

#[test]
fn path_annotated_parameter_is_not_sql_text() {
    assert_eq!(agl103("path_param"), 0);
}

#[test]
fn parameters_of_test_code_are_not_user_input() {
    // Test directories are skipped by default; include them so the rule's own test-code check runs.
    assert_eq!(agl103_with("test_code", &["--include-tests"]), 0);
}

#[test]
fn execute_on_a_non_database_object_is_not_a_sql_sink() {
    assert_eq!(agl103("non_sql_execute"), 0);
}
