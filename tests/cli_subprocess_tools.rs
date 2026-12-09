//! End-to-end checks of tool bodies that start processes through `asyncio` or run model
//! code with the current interpreter, through the real binary over
//! `tests/frameworks/subprocess_tools/`.

mod common;
use std::process::Command;

/// `(rule, line)` pairs reported for one fixture, preview rules included.
fn findings(fixture: &str) -> Vec<(String, u64)> {
    let path = format!(
        "{}/../../tests/frameworks/subprocess_tools/{fixture}",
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

fn lines_of(fixture: &str, rule: &str) -> Vec<u64> {
    findings(fixture)
        .into_iter()
        .filter(|(r, _)| r == rule)
        .map(|(_, line)| line)
        .collect()
}

#[test]
fn asyncio_shell_and_exec_with_tool_parameters_are_shell_sinks() {
    let lines = lines_of("async_shell.py", "ORG101");
    assert!(lines.contains(&9), "{lines:?}");
    assert!(lines.contains(&16), "{lines:?}");
}

#[test]
fn asyncio_fixed_program_and_quoted_operand_are_not_reported() {
    let lines = lines_of("async_shell.py", "ORG101");
    assert!(!lines.iter().any(|l| (22..=28).contains(l)), "{lines:?}");
}

#[test]
fn current_interpreter_running_model_code_is_reported() {
    let lines = lines_of("inline_python.py", "ORG101");
    assert_eq!(lines, vec![12]);
}
