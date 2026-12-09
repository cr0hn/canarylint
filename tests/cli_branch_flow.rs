//! End-to-end regressions for data flow through conditional branches.

mod common;
use std::{fs, process::Command};

fn check(body: &str) -> bool {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    let source =
        format!("import os\nfrom openai import OpenAI\nclient = OpenAI()\ndef run(flag):\n{body}");
    fs::write(dir.path().join("app.py"), source).expect("write project");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--select", "ORG101", "--format", "json", "."])
        .current_dir(dir.path())
        .output()
        .expect("run scanner");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .any(|finding| finding["rule_id"] == "ORG101")
}

const MODEL: &str = "client.responses.create(model='x', input='x').output_text";

#[test]
fn either_branch_can_supply_model_output_to_a_later_sink() {
    assert!(check(&format!(
        "    if flag:\n        command = {MODEL}\n    else:\n        command = 'date'\n    os.system(command)\n"
    )));
    assert!(check(&format!(
        "    if flag:\n        command = 'date'\n    else:\n        command = {MODEL}\n    os.system(command)\n"
    )));
    assert!(check(&format!(
        "    command = {MODEL}\n    if flag:\n        command = 'date'\n    os.system(command)\n"
    )));
    assert!(check(&format!(
        "    if flag:\n        command = 'date'\n    elif flag is None:\n        command = {MODEL}\n    else:\n        command = 'whoami'\n    os.system(command)\n"
    )));
}

#[test]
fn tainted_value_in_one_branch_does_not_flow_into_the_other_branch() {
    assert!(!check(&format!(
        "    if flag:\n        command = {MODEL}\n    else:\n        command = 'date'\n        os.system(command)\n"
    )));
    assert!(!check(&format!(
        "    command = 'date'\n    if flag:\n        command = {MODEL}\n    else:\n        os.system(command)\n"
    )));
    assert!(!check(
        "    if flag:\n        command = 'date'\n    else:\n        command = 'whoami'\n    os.system(command)\n"
    ));
}
