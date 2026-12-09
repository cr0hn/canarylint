//! End-to-end evidence that sink `arg`/`when` conditions decide which argument counts.

mod common;

use std::{fs, process::Command};

const PRELUDE: &str = "import subprocess\nimport sqlite3\nfrom agents import Agent, Runner\n\n\
agent = Agent(name='a')\n\n\nasync def run(topic, cursor):\n    \
result = await Runner.run(agent, topic)\n    out = result.final_output\n";

/// Scans one function body after the prelude; returns `(rule_id, confidence)` pairs.
fn scan(body: &str) -> Vec<(String, String)> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    let body = body.replace('\n', "\n    ");
    let source = format!("{PRELUDE}    {body}\n");
    fs::write(dir.path().join("agent.py"), source).expect("agent");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--format", "json"])
        .arg(dir.path())
        .output()
        .expect("scan");
    assert!(output.status.code() == Some(0) || output.status.code() == Some(1));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|f| {
            (
                f["rule_id"].as_str().expect("rule").to_owned(),
                f["confidence"].as_str().unwrap_or("").to_owned(),
            )
        })
        .collect()
}

fn has(findings: &[(String, String)], rule: &str) -> bool {
    findings.iter().any(|(id, _)| id == rule)
}

#[test]
fn timeout_and_cwd_are_not_the_command() {
    for body in [
        "subprocess.run(['ls'], timeout=out)",
        "subprocess.run(['ls'], cwd=out)",
        "subprocess.run(['ls', '-l'], env=out)",
    ] {
        let found = scan(body);
        assert!(!has(&found, "ORG101"), "{body}: {found:?}");
    }
}

#[test]
fn shell_true_with_model_command_is_reported() {
    let found = scan("subprocess.run(out, shell=True)");
    assert!(has(&found, "ORG101"), "{found:?}");
}

#[test]
fn fixed_program_with_model_argument_is_not_reported() {
    let found = scan("subprocess.run(['ls', out])");
    assert!(!has(&found, "ORG101"), "{found:?}");
}

#[test]
fn fixed_shell_interpreter_with_model_command_is_reported() {
    let found = scan("subprocess.run(['bash', '-c', out])");
    assert!(has(&found, "ORG101"), "{found:?}");
}

#[test]
fn bound_parameters_are_not_sql_but_an_interpolated_statement_is() {
    let safe =
        scan("cursor = sqlite3.connect(':memory:').cursor()\ncursor.execute('select ?', (out,))");
    assert!(!has(&safe, "ORG103"), "{safe:?}");
    let unsafe_sql =
        scan("cursor = sqlite3.connect(':memory:').cursor()\ncursor.execute(f'select {out}')");
    assert!(has(&unsafe_sql, "ORG103"), "{unsafe_sql:?}");
}
