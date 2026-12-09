//! End-to-end checks of AGL425 and AGL604 through the real binary over
//! `tests/frameworks/exposure/`: each rule reports its vulnerable fixture and not its fixed one.
use std::process::Command;

fn rule_lines(fixture: &str, rule: &str) -> Vec<u64> {
    let path = format!(
        "{}/../../tests/frameworks/exposure/{fixture}",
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
        .filter(|f| f["rule_id"] == rule)
        .map(|f| f["start"]["line"].as_u64().expect("line"))
        .collect()
}

#[test]
fn each_rule_reports_its_vulnerable_fixture_and_not_the_fixed_one() {
    for (rule, stem) in [("AGL425", "guardrail"), ("AGL604", "safety")] {
        assert_eq!(
            rule_lines(&format!("{stem}_vulnerable.py"), rule).len(),
            1,
            "{rule} vulnerable"
        );
        assert!(
            rule_lines(&format!("{stem}_fixed.py"), rule).is_empty(),
            "{rule} fixed"
        );
    }
}
