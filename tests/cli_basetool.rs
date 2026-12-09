//! End-to-end checks of tools written as classes or built from a function
//! (`BaseTool` subclasses, `StructuredTool.from_function`, `Tool`) through the real
//! binary over `tests/frameworks/basetool/`.

mod common;
use std::process::Command;

/// `(rule, line)` pairs reported for one fixture, preview rules included.
fn findings(fixture: &str) -> Vec<(String, u64)> {
    let path = format!(
        "{}/../../tests/frameworks/basetool/{fixture}",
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

#[test]
fn crewai_base_tool_run_parameter_reaches_a_shell() {
    assert!(reports("crew_shell.py", "ORG101", 11));
}

#[test]
fn langchain_base_tool_run_parameter_reaches_open() {
    assert!(reports("lc_open.py", "ORG104", 9));
}

#[test]
fn structured_tool_from_function_parameter_reaches_eval() {
    assert!(reports("lc_structured.py", "ORG102", 5));
}

#[test]
fn tool_constructor_function_parameter_reaches_exec() {
    assert!(reports("lc_tool.py", "ORG102", 5));
}

#[test]
fn base_tool_with_fixed_behaviour_reports_nothing() {
    assert!(findings("crew_fixed.py").is_empty());
}

#[test]
fn class_that_is_not_a_tool_is_not_marked() {
    assert!(findings("not_a_tool.py").is_empty());
}

#[test]
fn base_class_in_another_file_makes_a_tool() {
    assert!(reports("xfile", "ORG101", 8));
}

#[test]
fn shell_tool_through_same_file_base_needs_approval() {
    assert!(reports("crew_same_file_base.py", "AGL418", 12));
}

#[test]
fn run_parameter_flows_through_a_sibling_method() {
    assert!(reports("crew_method.py", "ORG102", 12));
}

#[test]
fn try_in_the_run_method_keeps_the_tool() {
    assert!(reports("crew_try_in_run.py", "ORG101", 12));
}

#[test]
fn try_in_an_unrelated_method_keeps_the_tool() {
    assert!(reports("crew_try_elsewhere.py", "ORG101", 17));
}
