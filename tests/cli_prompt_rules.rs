//! End-to-end: the prompt and model-output rules on their per-framework fixtures in
//! `tests/frameworks/<rule>/`: every `*_positive.py` reports the rule, every `*_negative.py`
//! does not.
use std::{fs, path::Path, process::Command};

fn rule_ids(fixture: &Path) -> Vec<String> {
    let dir = tempfile::tempdir().expect("temporary project");
    fs::copy(fixture, dir.path().join("app.py")).expect("copy fixture");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--preview", "--format", "json", "."])
        .current_dir(dir.path())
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

fn check_fixtures(rule: &str, frameworks: usize) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/frameworks")
        .join(rule.to_lowercase());
    let mut positives = 0;
    for entry in fs::read_dir(&dir).expect("fixture directory") {
        let path = entry.expect("fixture").path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let found = rule_ids(&path).iter().any(|r| r == rule);
        if name.ends_with("_positive.py") {
            positives += 1;
            assert!(found, "{name}: {rule} expected");
        } else if name.ends_with("_negative.py") {
            assert!(!found, "{name}: {rule} not expected");
        }
    }
    assert_eq!(positives, frameworks, "one positive per framework");
}

#[test]
fn agl422_crewai_delegation_to_a_powerful_tool() {
    check_fixtures("AGL422", 1);
}

#[test]
fn agl308_model_output_picks_the_function() {
    check_fixtures("AGL308", 3);
}

#[test]
fn agl307_request_input_in_the_system_prompt() {
    check_fixtures("AGL307", 6);
}

#[test]
fn agl608_external_content_written_to_agent_memory() {
    check_fixtures("AGL608", 2);
}

#[test]
fn agl609_unauthenticated_route_runs_a_powerful_agent() {
    check_fixtures("AGL609", 3);
}
