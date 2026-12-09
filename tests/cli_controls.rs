//! End-to-end: the real binary over the fixtures in `tests/frameworks/controls/`
//! (AGL205 shared memory key, AGL206 token passthrough, AGL417 model-defined sub-agents).
use std::{fs, path::Path, process::Command};

/// Rule ids reported for one fixture (preview rules on).
fn scan(fixture: &str) -> Vec<String> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/frameworks/controls")
        .join(format!("{fixture}.py"));
    let dir = tempfile::tempdir().expect("temporary project");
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

fn has(found: &[String], rule: &str) -> bool {
    found.iter().any(|f| f == rule)
}

#[test]
fn constant_chat_session_key_is_reported_and_a_per_user_key_is_clean() {
    assert!(has(&scan("memory_shared"), "AGL205"));
    assert!(!has(&scan("memory_per_user"), "AGL205"));
}

#[test]
fn forwarded_inbound_token_is_reported_and_a_service_credential_is_clean() {
    assert!(has(&scan("token_forwarded"), "AGL206"));
    assert!(!has(&scan("token_exchanged"), "AGL206"));
}

#[test]
fn model_defined_subagent_is_reported_and_a_fixed_one_is_clean() {
    assert!(has(&scan("subagent_model_defined"), "AGL417"));
    assert!(!has(&scan("subagent_fixed"), "AGL417"));
}
