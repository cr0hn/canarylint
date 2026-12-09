//! End-to-end evidence for the exact LLM-wrapper entries and the name-hint layer
//! (`spec: hints`): exact is high, hints are capped and say "inferred", resolved types win.

mod common;

use std::{fs, process::Command};

/// Scans one fixture of `tests/hints/`; returns the findings of the report.
fn scan(fixture: &str) -> Vec<serde_json::Value> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    let path = format!("{}/../../tests/hints/{fixture}", env!("CARGO_MANIFEST_DIR"));
    let source = fs::read_to_string(path).expect("fixture");
    fs::write(dir.path().join("agent.py"), source).expect("copy");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--format", "json"])
        .arg(dir.path())
        .output()
        .expect("scan");
    assert!(output.status.code() == Some(0) || output.status.code() == Some(1));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"].as_array().expect("findings").clone()
}

fn of_rule<'a>(findings: &'a [serde_json::Value], rule: &str) -> Vec<&'a serde_json::Value> {
    findings.iter().filter(|f| f["rule_id"] == rule).collect()
}

#[test]
fn llmchain_predict_into_shell_is_high() {
    let found = scan("llmchain_shell.py");
    let hits = of_rule(&found, "ORG101");
    assert_eq!(hits.len(), 1, "{found:?}");
    assert_eq!(hits[0]["confidence"], "high", "{hits:?}");
    assert!(!hits[0].to_string().contains("inferred"), "{hits:?}");
}

#[test]
fn resolved_object_named_llm_gets_no_hint_finding() {
    let found = scan("resolved_llm_named.py");
    assert!(of_rule(&found, "ORG102").is_empty(), "{found:?}");
}

#[test]
fn hinted_cursor_with_user_input_only_reports_nothing() {
    let found = scan("cursor_user_input.py");
    assert!(of_rule(&found, "ORG103").is_empty(), "{found:?}");
}

#[test]
fn local_llmchain_object_uses_the_exact_entry() {
    let found = scan("llmchain_local_shell.py");
    let hits = of_rule(&found, "ORG101");
    assert_eq!(hits.len(), 1, "{found:?}");
    assert_eq!(hits[0]["confidence"], "high", "{hits:?}");
    assert!(!hits[0].to_string().contains("inferred"), "{hits:?}");
}
