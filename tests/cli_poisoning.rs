//! End-to-end: AGL306 tool-description poisoning over the small fixtures in
//! `tests/poisoning/`.
use std::{fs, path::Path, process::Command};

/// (severity, confidence) of every AGL306 finding in the fixture.
fn scan(fixture: &str) -> Vec<(String, String)> {
    let dir = tempfile::tempdir().expect("temporary project");
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/poisoning")
        .join(fixture);
    fs::copy(src, dir.path().join("app.py")).expect("copy fixture");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--format", "json", "--preview", "."])
        .current_dir(dir.path())
        .output()
        .expect("run scanner");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|f| f["rule_id"] == "AGL306")
        .map(|f| {
            (
                f["severity"].as_str().unwrap_or("").to_owned(),
                f["confidence"].as_str().unwrap_or("").to_owned(),
            )
        })
        .collect()
}

#[test]
fn poisoned_tool_docstring_is_high_confidence() {
    let found = scan("poisoned.py");
    assert_eq!(found, vec![("high".to_owned(), "high".to_owned())]);
}

#[test]
fn benign_docstring_is_silent() {
    assert!(scan("benign.py").is_empty());
}

#[test]
fn invisible_unicode_in_a_description_is_reported() {
    assert_eq!(scan("invisible.py").len(), 1);
}

#[test]
fn a_single_weak_marker_is_silent() {
    assert!(scan("weak_only.py").is_empty());
}
