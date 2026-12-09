//! End-to-end check of the labelled corpus.
//!
//! The corpus under `tests/eval/cases/` holds one file that each rule must
//! report and two that it must not. This test runs the scanner over every
//! case and compares the result with `tests/eval/expected.json`.
//!
//! - A case a rule must report, and does: recorded as passing. If a later
//!   change makes the scanner stop reporting it, this test fails.
//! - A case a rule must report, and does not yet: recorded as not yet
//!   reported, and listed in the failure-free output. It does not fail the
//!   test, so that a rule can be added to the corpus before it works.
//! - A case a rule must not report, and does: always a failure. A false
//!   finding on a clean case is never accepted.
//!
//! A finding case counts as reported when the scanner reports the case's
//! rule on it, even if other rules report on the same code.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

#[derive(Deserialize)]
struct Case {
    path: String,
    expect: String,
    rule: String,
    #[allow(dead_code)]
    line: Option<u32>,
}

#[derive(Deserialize)]
struct Report {
    findings: Vec<Finding>,
}

#[derive(Deserialize)]
struct Finding {
    rule_id: String,
}

fn workspace_root() -> PathBuf {
    let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    path.pop();
    path.pop();
    path
}

/// The scanner binary Cargo built for this test run (respects CARGO_TARGET_DIR).
fn scanner() -> Result<PathBuf, String> {
    Ok(PathBuf::from(env!("CARGO_BIN_EXE_agentcanary")))
}

fn scan(case: &Case, scanner: &Path) -> Result<Report, String> {
    let path = workspace_root().join("tests/eval").join(&case.path);
    let output = Command::new(scanner)
        .arg("check")
        .arg(&path)
        .args(["--format", "json", "--preview"])
        .output()
        .map_err(|error| format!("cannot run the scanner: {error}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&text).map_err(|error| format!("{}: {error}", case.path))
}

#[test]
fn labelled_corpus_keeps_its_reported_cases_and_reports_no_clean_case() {
    let cases: Vec<Case> = serde_json::from_str(
        &std::fs::read_to_string(workspace_root().join("tests/eval/expected.json"))
            .expect("expected.json"),
    )
    .expect("expected.json is valid");

    let scanner = scanner().expect("the scanner binary can be built");
    let mut reported: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut not_yet: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut false_findings: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();

    for case in &cases {
        let report = match scan(case, &scanner) {
            Ok(report) => report,
            Err(error) => {
                errors.push(error);
                continue;
            }
        };
        let found = report.findings.iter().any(|f| f.rule_id == case.rule);
        let name = case.path.rsplit('/').next().unwrap_or(&case.path);
        match case.expect.as_str() {
            "finding" if found => reported.entry(&case.rule).or_default().push(name),
            "finding" => not_yet.entry(&case.rule).or_default().push(name),
            _ if found => false_findings.push(format!("{} on {name}", case.rule)),
            _ => {}
        }
    }

    eprintln!("reported finding cases per rule:");
    for (rule, names) in &reported {
        eprintln!("  {rule}: {}", names.join(", "));
    }
    eprintln!("finding cases not yet reported:");
    for (rule, names) in &not_yet {
        eprintln!("  {rule}: {}", names.join(", "));
    }

    assert!(
        errors.is_empty(),
        "cases that could not be scanned: {}",
        errors.join("; ")
    );
    assert!(
        false_findings.is_empty(),
        "a clean case was reported: {}",
        false_findings.join("; ")
    );

    // The floor. Each rule listed here reported its finding case when this
    // number was recorded. Raise it only when a rule starts reporting its
    // case; never lower it to make a change pass (lowered 10 to 8 only because the 14 removed rules took their finding cases with them).
    const REPORTED_FLOOR: usize = 8;
    let total: usize = reported.values().map(Vec::len).sum();
    assert!(
        total >= REPORTED_FLOOR,
        "the scanner reports {total} finding cases; it reported at least {REPORTED_FLOOR}. Cases lost: {:?}",
        not_yet
    );
}
