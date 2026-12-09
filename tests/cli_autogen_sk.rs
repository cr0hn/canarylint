//! End-to-end checks of the AutoGen (0.2, AG2, 0.4+) and Semantic Kernel surfaces through the
//! real binary over `tests/frameworks/autogen-sk/`.

mod common;
use std::process::Command;

/// `(rule, line)` pairs reported for one fixture file or directory, preview rules included.
fn findings(fixture: &str) -> Vec<(String, u64)> {
    let path = format!(
        "{}/../../tests/frameworks/autogen-sk/{fixture}",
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
fn use_docker_false_with_never_is_host_execution_and_bypass() {
    assert!(reports("exec_use_docker_false.py", "AGL415", 7));
    assert!(reports("exec_use_docker_false.py", "AGL405", 6));
}

#[test]
fn docker_or_disabled_execution_is_clean() {
    assert!(findings("exec_docker_clean.py").is_empty());
    assert!(findings("exec_docker_executor_04.py").is_empty());
}

#[test]
fn local_executor_in_04_is_host_execution() {
    assert!(reports("exec_local_executor_04.py", "AGL415", 4));
}

#[test]
fn registered_tool_parameter_reaches_a_shell() {
    assert!(reports("tool_shell.py", "ORG101", 12));
}

#[test]
fn kernel_function_parameter_reaches_a_shell() {
    assert!(reports("sk_plugin_shell.py", "ORG101", 9));
}

#[test]
fn initiate_chat_result_is_model_output() {
    assert!(reports("chat_output_eval.py", "ORG102", 9));
}

#[test]
fn team_without_a_limit_is_unbounded() {
    assert!(reports("team_no_limit.py", "AGL505", 7));
    assert!(lacks("team_limited.py", "AGL505"));
}

#[test]
fn missing_use_docker_is_native_execution_only_on_pyautogen_before_0_2_8() {
    assert!(reports("versions/legacy", "AGL415", 3));
    assert!(lacks("versions/modern", "AGL415"));
    assert!(lacks("versions/unpinned", "AGL415"));
}
