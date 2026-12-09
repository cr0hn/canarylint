//! End-to-end regressions for name resolution in framework recognition:
//! a call is recognized as the framework only when its root resolves, at
//! that position and scope, to the framework import.

mod common;
use std::process::Command;

/// Lines of the ORG101 findings (model output reaching a shell) in a fixture.
fn agl101_lines(fixture: &str) -> Vec<u64> {
    let path = format!(
        "{}/../../tests/recognize/{fixture}",
        env!("CARGO_MANIFEST_DIR")
    );
    let staged = common::stage(std::path::Path::new(&path));
    let path = staged.path().to_string_lossy().into_owned();
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--select", "ORG101", "--format", "json", &path])
        .output()
        .expect("run scanner");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|finding| finding["rule_id"] == "ORG101")
        .filter_map(|finding| finding["start"]["line"].as_u64())
        .collect()
}

#[test]
fn control_import_is_recognized() {
    assert_eq!(agl101_lines("control_import.py"), [6]);
}

#[test]
fn import_shadowed_by_a_local_assignment_is_not_the_framework() {
    assert!(agl101_lines("shadowed_import.py").is_empty());
}

#[test]
fn dotted_import_alias_is_recognized() {
    assert_eq!(agl101_lines("dotted_alias.py"), [6]);
}

#[test]
fn import_inside_a_function_only_applies_in_that_function() {
    assert_eq!(agl101_lines("function_scoped_import.py"), [9]);
}
