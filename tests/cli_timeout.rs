//! Distinguish a disabled agent turn limit from a network timeout.
use std::{fs, process::Command};

#[test]
fn turn_limit_and_network_timeout_are_distinct() {
    let dir = tempfile::tempdir().expect("temporary project");
    fs::write(
        dir.path().join("agent.py"),
        "from agents import Runner\n\nasync def run(agent):\n    await Runner.run(agent, 'hi', max_turns=None)\n",
    )
    .expect("write source");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .current_dir(dir.path())
        .args(["check", "--format", "json", "."])
        .output()
        .expect("run agentcanary");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    let findings = report["findings"].as_array().expect("findings");
    assert!(findings.iter().any(|f| f["rule_id"] == "AGL501"));
    assert!(!findings.iter().any(|f| f["rule_id"] == "AGL504"));
}
