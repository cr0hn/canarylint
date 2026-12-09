//! End-to-end checks of the NVIDIA surfaces (NIM clients, NeMo Guardrails, NeMo Agent
//! Toolkit) through the real binary over `tests/frameworks/nvidia/`.

mod common;
use std::process::Command;

/// `(rule, line)` pairs reported for one fixture, preview rules included.
fn findings(fixture: &str) -> Vec<(String, u64)> {
    let path = format!(
        "{}/../../tests/frameworks/nvidia/{fixture}",
        env!("CARGO_MANIFEST_DIR")
    );
    let staged = common::stage(std::path::Path::new(&path));
    let path = staged.path().to_string_lossy().into_owned();
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--preview", "--format", "json", &path])
        .output()
        .expect("run scanner");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|f| {
            (
                f["rule_id"].as_str().expect("rule").to_owned(),
                f["start"]["line"].as_u64().expect("line"),
            )
        })
        .collect()
}

fn reports(fixture: &str, rule: &str, line: u64) -> bool {
    findings(fixture).contains(&(rule.to_owned(), line))
}

fn lacks(fixture: &str, rule: &str) -> bool {
    findings(fixture).iter().all(|(id, _)| id != rule)
}

#[test]
fn nat_tool_parameter_reaches_a_shell() {
    assert!(reports("nat_tool_shell.py", "ORG101", 16));
}

#[test]
fn nat_config_value_is_not_model_controlled() {
    assert!(lacks("nat_tool_clean.py", "ORG101"));
}

#[test]
fn nat_runner_result_is_model_output() {
    assert!(reports("nat_runner_eval.py", "ORG102", 9));
    assert!(findings("nat_runner_clean.py").is_empty());
}

#[test]
fn chat_nvidia_output_reaches_eval() {
    assert!(reports("nim_eval.py", "ORG102", 8));
    assert!(findings("nim_clean.py").is_empty());
}

#[test]
fn chat_nvidia_bound_tool_call_reaches_a_shell() {
    assert!(reports("nim_tool_calls.py", "ORG101", 11));
}

#[test]
fn openai_client_on_an_nvidia_endpoint_is_still_openai() {
    assert!(reports("nim_openai_base_url.py", "ORG102", 13));
}

#[test]
fn rails_check_result_ignored() {
    assert!(reports("rails_check_ignored.py", "AGL304", 7));
    assert!(findings("rails_check_used.py").is_empty());
}

#[test]
fn rails_disabled_per_call_or_non_raising_middleware_fail_open() {
    assert!(reports("rails_input_off.py", "AGL305", 7));
    assert!(reports("rails_middleware_open.py", "AGL305", 3));
    assert!(findings("rails_correct.py").is_empty());
}

#[test]
fn raw_model_call_beside_unused_rails() {
    assert!(reports("rails_raw_bypass.py", "AGL305", 6));
}

#[test]
fn rails_output_is_model_output() {
    assert!(reports("rails_output_eval.py", "ORG102", 8));
}
