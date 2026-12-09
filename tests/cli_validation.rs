//! End-to-end: sanitizer-by-validation over the fixtures in `tests/validation/`.

mod common;

use std::{fs, path::Path, process::Command};

/// Rule ids reported for one fixture copied to `agent.py` of a fresh project.
fn scan(fixture: &str) -> Vec<String> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/validation")
        .join(fixture);
    fs::copy(source, dir.path().join("agent.py")).expect("fixture");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--format", "json"])
        .arg(dir.path())
        .output()
        .expect("scan");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|f| f["rule_id"].as_str().expect("rule").to_owned())
        .collect()
}

#[test]
fn guarded_values_are_clean() {
    for case in [
        "allowlist_raise",
        "allowlist_true_branch",
        "assert_membership",
        "regex_fullmatch",
        "isalnum_guard",
        "local_validator_call",
    ] {
        let found = scan(&format!("{case}.py"));
        assert!(found.is_empty(), "{case}: {found:?}");
    }
}

#[test]
fn execute_on_a_typed_instance_connection_is_the_sql_sink() {
    for case in [
        "sql_self_conn_cursor_fstring",
        "sql_self_conn_direct_fstring",
        "sql_self_conn_cursor_chained",
    ] {
        let found = scan(&format!("{case}.py"));
        assert!(found.contains(&"ORG103".to_owned()), "{case}: {found:?}");
    }
    let found = scan("sql_self_conn_parameterized.py");
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn unguarded_or_weakly_guarded_values_are_reported() {
    for case in [
        "control_no_guard",
        "allowlist_one_branch_only",
        "reassigned_after_guard",
        "unknown_guard_function",
        "regex_search_unanchored",
    ] {
        let found = scan(&format!("{case}.py"));
        assert!(found.contains(&"ORG101".to_owned()), "{case}: {found:?}");
    }
}
