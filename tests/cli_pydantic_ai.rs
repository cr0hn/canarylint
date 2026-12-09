//! End-to-end: the real binary over the Pydantic AI fixtures in `tests/frameworks/pydantic-ai/`.

mod common;
use std::{fs, path::Path, process::Command};

/// Rule ids reported for one fixture (preview rules on), with optional extra project files.
fn scan_with(fixture: &str, extra: &[(&str, &str)]) -> Vec<String> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/frameworks/pydantic-ai")
        .join(format!("{fixture}.py"));
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    fs::copy(&source, dir.path().join("app.py")).expect("copy fixture");
    for (name, text) in extra {
        fs::write(dir.path().join(name), text).expect("extra file");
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

fn scan(fixture: &str) -> Vec<String> {
    scan_with(fixture, &[])
}

fn has(found: &[String], rule: &str) -> bool {
    found.iter().any(|f| f == rule)
}

#[test]
fn function_toolset_tool_reaching_a_shell_is_reported() {
    let found = scan("toolset_shell");
    assert!(has(&found, "ORG101"), "got {found:?}");
}

#[test]
fn approval_without_a_deferred_output_type_is_reported() {
    let found = scan("approval_unroutable");
    assert!(has(&found, "AGL413"), "got {found:?}");
}

#[test]
fn approval_with_a_deferred_output_type_is_clean() {
    let found = scan("approval_routed");
    assert!(!has(&found, "AGL413"), "got {found:?}");
}

#[test]
fn mcp_stdio_with_the_parent_environment_is_reported() {
    let found = scan("mcp_env_inherited");
    assert!(has(&found, "AGL414"), "got {found:?}");
}

#[test]
fn mcp_stdio_with_an_explicit_environment_is_clean() {
    let found = scan("mcp_env_clean");
    assert!(!has(&found, "AGL414"), "got {found:?}");
}

#[test]
fn hosted_mcp_without_an_allow_list_is_reported() {
    let found = scan("hosted_mcp_open");
    assert!(has(&found, "AGL414"), "got {found:?}");
}

#[test]
fn hosted_mcp_with_an_allow_list_is_clean() {
    let found = scan("hosted_mcp_listed");
    assert!(!has(&found, "AGL414"), "got {found:?}");
}

#[test]
fn web_fetch_with_local_urls_is_reported() {
    let found = scan("web_fetch_local");
    assert!(has(&found, "AGL414"), "got {found:?}");
}

#[test]
fn usage_limits_from_the_usage_module_with_no_request_limit_is_reported() {
    let found = scan("usage_limits_module_path");
    assert!(has(&found, "AGL501"), "got {found:?}");
}

/// The tainted MCP command sink exists only for the 0.0.55 .. 1.x classes.
#[test]
fn tainted_mcp_command_applies_on_a_v1_pin() {
    let found = scan_with(
        "mcp_command_tainted",
        &[(
            "requirements.txt",
            "pydantic-ai-slim==1.20.0\npydantic-ai==1.20.0\n",
        )],
    );
    assert!(has(&found, "ORG101"), "got {found:?}");
}

#[test]
fn tainted_mcp_command_does_not_apply_on_a_v2_pin() {
    let found = scan_with(
        "mcp_command_tainted",
        &[(
            "requirements.txt",
            "pydantic-ai-slim==2.0.0\npydantic-ai==2.0.0\n",
        )],
    );
    assert!(!has(&found, "ORG101"), "got {found:?}");
}

#[test]
fn tainted_mcp_command_applies_when_the_version_is_unknown() {
    let found = scan("mcp_command_tainted");
    assert!(has(&found, "ORG101"), "got {found:?}");
}

#[test]
fn fixed_mcp_command_is_clean() {
    let found = scan_with(
        "mcp_command_fixed",
        &[("requirements.txt", "pydantic-ai==1.0.0\n")],
    );
    assert!(!has(&found, "ORG101"), "got {found:?}");
}
