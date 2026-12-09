//! End-to-end checks for discarded results of imported validation functions.
use std::{fs, process::Command};

fn scan(checks: &str, body: &str, decoy: Option<&str>) -> Vec<serde_json::Value> {
    let dir = tempfile::tempdir().expect("temporary project");
    fs::write(dir.path().join("checks.py"), checks).expect("write checks");
    fs::write(dir.path().join("executor.py"), body).expect("write executor");
    if let Some(decoy) = decoy {
        fs::create_dir(dir.path().join("other")).expect("create decoy dir");
        fs::write(dir.path().join("other/checks.py"), decoy).expect("write decoy");
    }
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args([
            "check",
            "--preview",
            "--select",
            "AGL304",
            "--format",
            "json",
            ".",
        ])
        .current_dir(dir.path())
        .output()
        .expect("scan");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"].as_array().expect("findings").clone()
}

const CHECK: &str =
    "def confirm_signature(token: str) -> bool:\n    return token.startswith('signed:')\n";
const CALL: &str =
    "from checks import confirm_signature as verify\ndef run(token):\n    verify(token)\n";

#[test]
fn discarded_imported_verdict_is_reported() {
    let findings = scan(CHECK, CALL, None);
    assert!(
        findings
            .iter()
            .any(|f| f["rule_id"] == "AGL304" && f["path"] == "executor.py"),
        "{findings:?}"
    );
}

#[test]
fn used_verdict_and_unrelated_homonym_do_not_report() {
    let used = "from checks import confirm_signature as verify\ndef run(token):\n    if not verify(token):\n        raise ValueError()\n";
    assert!(scan(CHECK, used, None).is_empty());
    let enforcing =
        "def confirm_signature(token: str):\n    if not token:\n        raise ValueError()\n";
    assert!(scan(enforcing, CALL, Some(CHECK)).is_empty());
    let shadowed = "from checks import confirm_signature as verify\ndef run(token, verify):\n    verify(token)\n";
    assert!(scan(CHECK, shadowed, None).is_empty());
    let replaced =
        "def confirm_signature(token: str) -> bool:\n    return True\nconfirm_signature = print\n";
    assert!(scan(replaced, CALL, None).is_empty());
}

#[test]
fn discarded_status_of_mutating_functions_is_not_a_validation() {
    let call =
        "from checks import confirm_signature as verify\ndef run(token):\n    verify(token)\n";
    let cleanup = "def confirm_signature(token: str) -> bool:\n    try:\n        remove(token)\n        return True\n    except OSError:\n        return False\n";
    assert!(scan(cleanup, call, None).is_empty());
    let file_write = "def confirm_signature(token: str) -> bool:\n    with open('output', 'w') as f:\n        f.write(token)\n    return True\n";
    assert!(scan(file_write, call, None).is_empty());
    let disguised = "def confirm_signature(token: str) -> bool:\n    return dangerous(token)\n";
    assert!(scan(disguised, call, None).is_empty());
    let overloaded = "def confirm_signature(token) -> bool:\n    return token == 'yes'\n";
    assert!(scan(overloaded, call, None).is_empty());
}
