//! End-to-end: the real binary over the Anthropic fixtures in
//! `tests/frameworks/anthropic/`. Each surface has a finding case and a clean case.

mod common;
use std::{fs, path::Path, process::Command};

/// Rule ids reported for one fixture (preview rules on).
fn scan(fixture: &str) -> Vec<String> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/frameworks/anthropic")
        .join(format!("{fixture}.py"));
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    fs::copy(&source, dir.path().join("app.py")).expect("copy fixture");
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

fn expect(fixture: &str, present: &[&str], absent: &[&str]) {
    let found = scan(fixture);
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
fn tool_use_input_reaching_a_shell_is_reported() {
    expect("tool_use_to_shell", &["ORG101"], &[]);
}

#[test]
fn quoted_response_text_is_clean() {
    expect("tool_use_clean", &[], &["ORG101"]);
}

#[test]
fn tool_runner_without_max_iterations_is_reported() {
    expect("tool_runner_unbounded", &["AGL505"], &["AGL501"]);
}

#[test]
fn tool_runner_with_none_is_a_disabled_limit() {
    expect("tool_runner_disabled", &["AGL501"], &["AGL505"]);
}

#[test]
fn tool_runner_with_max_iterations_is_clean() {
    expect("tool_runner_bounded", &[], &["AGL501", "AGL505"]);
}

#[test]
fn beta_tool_parameter_reaching_a_shell_is_reported() {
    expect("beta_tool_shell", &["ORG101"], &[]);
}

#[test]
fn beta_tool_with_a_fixed_command_is_clean() {
    expect("beta_tool_clean", &[], &["ORG101", "AGL418"]);
}

#[test]
fn bypass_permissions_with_bash_is_reported() {
    expect("sdk_bypass", &["AGL405", "AGL418"], &["AGL505"]);
}

#[test]
fn can_use_tool_gate_is_clean() {
    expect("sdk_gated", &[], &["AGL418", "AGL405", "AGL505"]);
}

#[test]
fn bypass_with_a_pre_tool_use_hook_is_clean() {
    expect("sdk_bypass_with_hook", &[], &["AGL418", "AGL405"]);
}

#[test]
fn sdk_run_without_a_bound_is_reported_once() {
    expect("sdk_unbounded", &["AGL505"], &["AGL501", "AGL502"]);
}

#[test]
fn sdk_max_turns_none_is_a_disabled_limit() {
    expect("sdk_limit_disabled", &["AGL501"], &["AGL505"]);
}

#[test]
fn sdk_tool_argument_reaching_a_shell_is_reported() {
    expect("sdk_tool_shell", &["ORG101"], &[]);
}

#[test]
fn sdk_tool_without_a_sink_is_clean() {
    expect("sdk_tool_clean", &[], &["ORG101", "AGL418"]);
}

#[test]
fn managed_always_allow_and_no_budget_are_reported() {
    expect("managed_always_allow", &["AGL418", "AGL505"], &[]);
}

#[test]
fn managed_confirmation_and_budget_are_clean() {
    expect("managed_confirmed", &[], &["AGL418", "AGL505"]);
}

#[test]
fn secret_in_bedrock_message_is_reported_and_plain_value_is_not() {
    expect("request_secret", &["AGL202"], &[]);
    expect("request_plain", &[], &["AGL202"]);
}
