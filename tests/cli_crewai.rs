//! End-to-end: the real binary over the CrewAI fixtures in `tests/frameworks/crewai/`, with a
//! `requirements.txt` pin where the case is version-gated (docs/frameworks/model-crewai.md).

mod common;
use std::{fs, path::Path, process::Command};

/// Rule ids reported for one fixture (preview rules on), with an optional `requirements.txt`.
fn scan(fixture: &str, requirements: Option<&str>) -> Vec<String> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/frameworks/crewai")
        .join(format!("{fixture}.py"));
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    fs::copy(&source, dir.path().join("app.py")).expect("copy fixture");
    if let Some(text) = requirements {
        fs::write(dir.path().join("requirements.txt"), text).expect("requirements");
    }
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--preview", "--format", "json", "."])
        .current_dir(dir.path())
        .output()
        .expect("run scanner");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|f| f["rule_id"].as_str().expect("rule").to_owned())
        .collect()
}

fn expect(fixture: &str, requirements: Option<&str>, present: &[&str], absent: &[&str]) {
    let found = scan(fixture, requirements);
    for id in present {
        assert!(
            found.iter().any(|f| f == id),
            "{fixture}: want {id}, got {found:?}"
        );
    }
    for id in absent {
        assert!(
            !found.iter().any(|f| f == id),
            "{fixture}: unwanted {id}, got {found:?}"
        );
    }
}

#[test]
fn unsafe_code_interpreter_is_reported() {
    expect("code_interpreter_unsafe", None, &["AGL406"], &["AGL407"]);
}

#[test]
fn unsafe_code_interpreter_is_gone_in_the_removal_release() {
    // The class was removed from crewai-tools 1.14: the knob no longer exists.
    expect(
        "code_interpreter_unsafe",
        Some("crewai-tools==1.14.0\n"),
        &[],
        &["AGL406", "AGL407"],
    );
}

#[test]
fn agent_unsafe_code_execution_is_reported() {
    expect(
        "agent_code_unsafe",
        Some("crewai==0.80.0\n"),
        &["AGL406"],
        &[],
    );
}

#[test]
fn agent_unsafe_code_execution_through_the_module_path_is_reported() {
    expect(
        "module_path_agent",
        Some("crewai==1.0.0\n"),
        &["AGL406"],
        &[],
    );
}

#[test]
fn agent_unsafe_code_execution_is_a_noop_from_1_14() {
    expect(
        "agent_code_unsafe",
        Some("crewai==1.15.50\n"),
        &[],
        &["AGL406"],
    );
}

#[test]
fn default_interpreter_falls_back_on_the_pinned_range() {
    expect(
        "code_interpreter_default",
        Some("crewai-tools==0.76.0\n"),
        &["AGL407"],
        &["AGL406"],
    );
}

#[test]
fn default_interpreter_fails_closed_on_a_later_release() {
    expect(
        "code_interpreter_default",
        Some("crewai-tools==1.13.0\n"),
        &[],
        &["AGL406", "AGL407"],
    );
}

#[test]
fn agent_safe_code_execution_follows_the_tools_version() {
    expect(
        "agent_code_safe",
        Some("crewai-tools==1.5.0\n"),
        &["AGL407"],
        &["AGL406"],
    );
    expect(
        "agent_code_safe",
        Some("crewai-tools==1.13.0\n"),
        &[],
        &["AGL407"],
    );
}

#[test]
fn file_tools_are_unconfined_before_1_14() {
    expect(
        "file_tools",
        Some("crewai-tools==0.76.0\n"),
        &["AGL408"],
        &[],
    );
}

#[test]
fn file_tools_are_confined_from_1_14() {
    expect(
        "file_tools",
        Some("crewai-tools==1.15.50\n"),
        &[],
        &["AGL408"],
    );
}

#[test]
fn widened_base_dir_is_reported_on_a_confined_version() {
    expect(
        "file_tool_root",
        Some("crewai-tools==1.15.0\n"),
        &["AGL408"],
        &[],
    );
}

#[test]
fn nl2sql_with_dml_is_reported() {
    expect("nl2sql_dml", None, &["AGL409"], &[]);
}

#[test]
fn nl2sql_read_only_is_clean() {
    expect("nl2sql_readonly", None, &[], &["AGL409"]);
}

#[test]
fn legacy_tool_decorator_parameters_are_model_controlled() {
    // `from crewai_tools import tool` (before crewai-tools 0.80): the parameter reaches a shell.
    expect(
        "legacy_tool",
        Some("crewai-tools==0.60.0\n"),
        &["ORG101"],
        &[],
    );
}
