//! End-to-end: membership in a constant collection validates the tested value, also as a
//! comprehension filter; a mutated collection does not (fixtures in `tests/allowlist_in/`).

mod common;

use std::{fs, path::Path, process::Command};

/// Rule ids reported for one fixture copied to `agent.py` of a fresh project.
fn scan(fixture: &str) -> Vec<String> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/allowlist_in")
        .join(fixture);
    fs::copy(source, dir.path().join("agent.py")).expect("fixture");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--format", "json", "--preview"])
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
fn constant_allowlists_clear_the_path_finding() {
    for case in ["comprehension_filter.py", "membership_guard.py"] {
        let found = scan(case);
        assert!(!found.contains(&"ORG104".to_owned()), "{case}: {found:?}");
    }
}

#[test]
fn unfiltered_or_mutated_collections_still_report() {
    for case in ["comprehension_unfiltered.py", "mutated_collection.py"] {
        let found = scan(case);
        assert!(found.contains(&"ORG104".to_owned()), "{case}: {found:?}");
    }
}
