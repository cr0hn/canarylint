//! End-to-end: try/except/else/finally flow over the fixtures in `tests/control_flow/`.

mod common;

use std::{fs, path::Path, process::Command};

/// Rule ids reported for one fixture copied to `agent.py` of a fresh project.
fn scan(fixture: &str) -> Vec<String> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/control_flow")
        .join(fixture);
    fs::copy(source, dir.path().join("agent.py")).expect("fixture");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--format", "json"])
        .arg(dir.path())
        .output()
        .expect("scan");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|f| f["rule_id"].as_str().expect("rule").to_owned())
        .collect()
}

#[test]
fn a_sink_inside_a_try_in_a_callee_is_reached_from_the_tool_parameter() {
    let found = scan("tool_try_exec.py");
    assert!(found.contains(&"ORG102".to_owned()), "{found:?}");
}

#[test]
fn a_sink_inside_try_finally_is_reached() {
    let found = scan("tool_try_finally_exec.py");
    assert!(found.contains(&"ORG102".to_owned()), "{found:?}");
}

#[test]
fn the_handler_name_carries_what_the_block_raised() {
    let found = scan("handler_message_sink.py");
    assert!(found.contains(&"ORG101".to_owned()), "{found:?}");
}

#[test]
fn a_guard_in_a_try_with_a_pass_handler_does_not_sanitize() {
    // The raising path skips the rest of the block and continues unguarded.
    let found = scan("guard_pass_handler.py");
    assert!(found.contains(&"ORG101".to_owned()), "{found:?}");
}

#[test]
fn a_guard_sanitizes_when_every_path_to_the_sink_is_guarded() {
    // The handler returns, or the sink is in `else` (never after a raise).
    for case in ["guard_return_handler.py", "guard_else_only.py"] {
        let found = scan(case);
        assert!(!found.contains(&"ORG101".to_owned()), "{case}: {found:?}");
    }
}
