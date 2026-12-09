//! End-to-end: the real binary over the OpenAI Agents SDK fixtures in
//! `tests/frameworks/openai/`, including version-gated cases (a requirements pin).
use std::{fs, path::Path, process::Command};

/// Rule ids reported for one fixture (preview rules on), with an optional requirements file.
fn scan(fixture: &str, requirements: Option<&str>) -> Vec<String> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/frameworks/openai")
        .join(fixture);
    let dir = tempfile::tempdir().expect("temporary project");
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

fn has(fixture: &str, requirements: Option<&str>, rule: &str) -> bool {
    scan(fixture, requirements).iter().any(|f| f == rule)
}

#[test]
fn shell_tool_without_approval_is_reported() {
    assert!(has("shell_no_approval.py", None, "AGL418"));
    assert!(!has("shell_approved.py", None, "AGL418"));
}

#[test]
fn local_shell_tool_has_no_approval_field() {
    assert!(has("local_shell.py", None, "AGL418"));
}

#[test]
fn apply_patch_without_approval_is_reported() {
    assert!(has("apply_patch_no_approval.py", None, "AGL418"));
}

#[test]
fn computer_tool_safety_check() {
    assert!(has("computer_no_safety_check.py", None, "AGL405"));
    assert!(!has("computer_with_safety_check.py", None, "AGL405"));
}

#[test]
fn hosted_mcp_never_is_reported() {
    assert!(has("hosted_mcp_never.py", None, "AGL405"));
    assert!(!has("hosted_mcp_always.py", None, "AGL405"));
}

#[test]
fn shell_and_patch_tools_do_not_exist_before_0_6() {
    let old = Some("openai-agents==0.5.0\n");
    assert!(!has("shell_no_approval.py", old, "AGL418"));
    assert!(!has("apply_patch_no_approval.py", old, "AGL418"));
    let new = Some("openai-agents==0.26.2\n");
    assert!(has("shell_no_approval.py", new, "AGL418"));
    assert!(has("apply_patch_no_approval.py", new, "AGL418"));
}

#[test]
fn secret_in_direct_request_content_is_reported() {
    assert!(has("request_secret_chat.py", None, "AGL202"));
    assert!(has("request_secret_responses.py", None, "AGL202"));
    assert!(!has("request_plain.py", None, "AGL202"));
}

#[test]
fn secret_in_instructions_is_reported() {
    assert!(has("instruction_secret.py", None, "AGL202"));
}

#[test]
fn provider_key_literal_in_instructions_is_reported() {
    assert!(has("instruction_literal_key.py", None, "AGL202"));
    assert!(!has("instruction_literal_plain.py", None, "AGL202"));
}

#[test]
fn secret_in_instructions_and_input_of_one_call_is_two_sites() {
    // Two distinct leaf expressions in one call: two real sites, no duplicate per site.
    let count = scan("instruction_and_input_secret.py", None)
        .iter()
        .filter(|id| *id == "AGL202")
        .count();
    assert_eq!(count, 2);
}

#[test]
fn tool_returning_a_secret_is_reported() {
    assert!(has("tool_returns_secret.py", None, "AGL204"));
    assert!(has("listed_tool_returns_secret.py", None, "AGL204"));
    assert!(!has("tool_returns_plain.py", None, "AGL204"));
}
