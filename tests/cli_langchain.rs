//! End-to-end checks of the LangChain / LangGraph model (docs/frameworks/model-langchain.md)
//! through the real binary over `tests/frameworks/langchain/`, including the version gates:
//! a `requirements.txt` pin makes a rule apply or not.
use std::{fs, process::Command};

const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/frameworks/langchain"
);

/// Rule ids reported for one fixture copied next to an optional `requirements.txt`.
fn rules(fixture: &str, requirements: Option<&str>) -> Vec<String> {
    let dir = tempfile::tempdir().expect("temporary project");
    fs::copy(format!("{FIXTURES}/{fixture}"), dir.path().join(fixture)).expect("fixture");
    if let Some(text) = requirements {
        fs::write(dir.path().join("requirements.txt"), text).expect("requirements");
    }
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--preview", "--format", "json"])
        .arg(dir.path())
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
    rules(fixture, requirements).iter().any(|r| r == rule)
}

#[test]
fn dangerous_code_opt_in_is_reported() {
    assert!(has("pandas_dangerous.py", None, "AGL405"));
}

#[test]
fn dangerous_code_flag_left_false_is_clean() {
    assert!(!has("pandas_gated.py", None, "AGL405"));
}

#[test]
fn dangerous_code_flag_exists_only_from_experimental_0_0_61() {
    let old = Some("langchain-experimental==0.0.60\n");
    let new = Some("langchain-experimental==0.3.4\n");
    assert!(!has("pandas_dangerous.py", old, "AGL405"));
    assert!(has("pandas_dangerous.py", new, "AGL405"));
}

#[test]
fn dangerous_requests_and_tools_opt_ins_are_reported() {
    let found = rules("requests_dangerous.py", None);
    assert_eq!(
        found.iter().filter(|r| *r == "AGL405").count(),
        2,
        "{found:?}"
    );
}

#[test]
fn python_repl_tool_runs_code_without_approval() {
    assert!(has("repl_tool.py", None, "AGL418"));
}

#[test]
fn shell_tool_is_reported_unless_it_asks_a_human() {
    assert!(has("shell_ungated.py", None, "AGL418"));
    assert!(!has("shell_gated.py", None, "AGL418"));
}

#[test]
fn shell_middleware_on_the_host_is_reported_only_from_langchain_1() {
    assert!(has(
        "shell_middleware.py",
        Some("langchain==1.5.2\n"),
        "AGL418"
    ));
    assert!(!has(
        "shell_middleware.py",
        Some("langchain==0.3.27\n"),
        "AGL418"
    ));
}

#[test]
fn agent_executor_without_an_iteration_limit_is_reported_before_langchain_1() {
    assert!(has(
        "executor_unbounded.py",
        Some("langchain==0.3.27\n"),
        "AGL501"
    ));
    assert!(!has(
        "executor_unbounded.py",
        Some("langchain==1.5.2\n"),
        "AGL501"
    ));
}

#[test]
fn langgraph_run_without_recursion_limit_depends_on_the_pinned_version() {
    assert!(has(
        "react_unbounded.py",
        Some("langgraph==1.2.25\n"),
        "AGL505"
    ));
    assert!(!has(
        "react_unbounded.py",
        Some("langgraph==1.0.1\n"),
        "AGL505"
    ));
    assert!(!has("react_unbounded.py", None, "AGL505"));
}

#[test]
fn langgraph_run_with_a_recursion_limit_is_clean() {
    assert!(!has(
        "react_bounded.py",
        Some("langgraph==1.2.25\n"),
        "AGL505"
    ));
}

#[test]
fn human_in_the_loop_entry_approves_the_listed_tool_only() {
    assert!(!has("hitl_listed.py", None, "AGL418"));
    assert!(has("hitl_auto_approved.py", None, "AGL418"));
}
