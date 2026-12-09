//! End-to-end: the real binary over the fixtures in `tests/frameworks/limits-config/`
//! (AGL506 model call with no ceiling, AGL507 unbounded history, AGL605 remote MCP over HTTP
//! or without credentials, AGL606 A2A card with no security scheme, AGL607 unpinned hub prompt).
use std::{fs, path::Path, process::Command};

/// Rule ids reported for one fixture (preview rules on).
fn scan(fixture: &str) -> Vec<String> {
    scan_with(fixture, &["--preview"])
}

fn scan_with(fixture: &str, flags: &[&str]) -> Vec<String> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/frameworks/limits-config")
        .join(format!("{fixture}.py"));
    let dir = tempfile::tempdir().expect("temporary project");
    fs::copy(&source, dir.path().join("app.py")).expect("copy fixture");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--format", "json", "."])
        .args(flags)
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

fn pair(rule: &str, positive: &str, negative: &str) {
    let found = scan(positive);
    assert!(found.iter().any(|f| f == rule), "{positive}: {found:?}");
    let clean = scan(negative);
    assert!(!clean.iter().any(|f| f == rule), "{negative}: {clean:?}");
}

#[test]
fn model_call_without_ceiling_is_in_the_default_set() {
    let found = scan_with("chat_openai_unbounded", &[]);
    assert!(found.iter().any(|f| f == "AGL506"), "{found:?}");
}

#[test]
fn model_call_without_ceiling_is_reported() {
    pair("AGL506", "openai_no_max_tokens", "openai_max_tokens");
    pair("AGL506", "chat_openai_unbounded", "chat_openai_bounded");
}

#[test]
fn buffer_memory_is_reported_and_window_memory_is_clean() {
    pair("AGL507", "memory_buffer", "memory_window");
}

#[test]
fn remote_mcp_without_tls_or_auth_is_reported() {
    pair("AGL605", "mcp_plain_http", "mcp_https_auth");
    pair("AGL605", "mcp_adapters_no_auth", "mcp_adapters_auth");
    pair("AGL605", "agents_mcp_plain_http", "agents_mcp_auth");
}

#[test]
fn a2a_card_without_security_is_reported() {
    pair("AGL606", "a2a_card_open", "a2a_card_secured");
}

#[test]
fn unpinned_remote_prompt_is_reported() {
    pair("AGL607", "hub_unpinned", "hub_pinned");
}
