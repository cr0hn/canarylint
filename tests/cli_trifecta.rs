//! End-to-end checks of AGL416 (lethal trifecta) through the real binary over
//! `tests/frameworks/trifecta/`.
use std::process::Command;

/// `(line, message)` for every AGL416 finding of one fixture.
fn findings(fixture: &str) -> Vec<(u64, String)> {
    let path = format!(
        "{}/../../tests/frameworks/trifecta/{fixture}",
        env!("CARGO_MANIFEST_DIR")
    );
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--preview", "--format", "json", &path])
        .output()
        .expect("run scanner");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|f| f["rule_id"] == "AGL416")
        .map(|f| {
            (
                f["start"]["line"].as_u64().expect("line"),
                f["message"].as_str().expect("message").to_owned(),
            )
        })
        .collect()
}

#[test]
fn agent_with_all_three_capabilities_is_reported_once() {
    let found = findings("all_three.py");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].1.contains("assistant"));
}

#[test]
fn agent_with_two_capabilities_is_clean() {
    assert!(findings("two_only.py").is_empty());
}

#[test]
fn capabilities_split_across_a_handoff_are_reported_on_the_delegating_agent() {
    let found = findings("split_handoff.py");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].1.contains("triage"));
}
