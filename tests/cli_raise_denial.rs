//! End-to-end: a project function that denies its parameter by raising is a validator at its
//! call sites, in the same file, across files and through a wrapper.

mod common;

use std::{fs, process::Command};

const AGENT_HEAD: &str =
    "import subprocess\n\nfrom agents import Agent, Runner\n\nagent = Agent(name=\"a\")\n";

const ALLOWED: &str = "def allowed(value):\n    return value.split()[0] in {\"ls\", \"pwd\"}\n";

/// Rule ids reported for a project made of `(file, code)` pairs.
fn scan(files: &[(&str, &str)]) -> Vec<String> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    for (name, code) in files {
        fs::write(dir.path().join(name), code).expect("fixture");
    }
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--format", "json"])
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

/// An agent whose model output reaches a shell after `call`.
fn agent(guard: &str, call: &str) -> String {
    format!(
        "{AGENT_HEAD}\n{guard}\n\nasync def run(topic):\n    result = await Runner.run(agent, topic)\n    out = result.final_output\n    {call}\n    subprocess.run(out, shell=True)\n"
    )
}

fn deny() -> String {
    format!(
        "{ALLOWED}\n\ndef check(value):\n    if not allowed(value):\n        raise PermissionError(value)\n"
    )
}

#[test]
fn denial_by_raising_sanitizes_the_argument() {
    let unguarded = scan(&[("agent.py", &agent(ALLOWED, "pass"))]);
    assert!(unguarded.contains(&"ORG101".to_owned()), "{unguarded:?}");

    let found = scan(&[("agent.py", &agent(&deny(), "check(out)"))]);
    assert!(found.is_empty(), "same file: {found:?}");

    let asserted = format!("{ALLOWED}\n\ndef check(value):\n    assert allowed(value)\n");
    let found = scan(&[("agent.py", &agent(&asserted, "check(out)"))]);
    assert!(found.is_empty(), "assert: {found:?}");

    let wrapper = format!("{}\n\ndef authorize(value):\n    check(value)\n", deny());
    let found = scan(&[("agent.py", &agent(&wrapper, "authorize(out)"))]);
    assert!(found.is_empty(), "wrapper: {found:?}");

    let found = scan(&[
        ("policy.py", &deny()),
        ("agent.py", &agent("from policy import check", "check(out)")),
    ]);
    assert!(found.is_empty(), "cross file: {found:?}");
}

#[test]
fn raises_that_are_not_a_denial_of_the_argument_still_report() {
    let cases = [
        // Raise that tests nothing about the value.
        "def check(value):\n    print(value)\n    if DEBUG:\n        raise RuntimeError()\n"
            .to_owned(),
        // A library error re-raised.
        "def check(value):\n    try:\n        open(value)\n    except OSError as e:\n        raise PermissionError() from e\n"
            .to_owned(),
        // Denial on one branch only.
        format!(
            "{ALLOWED}\n\ndef check(value, strict=False):\n    if strict:\n        if not allowed(value):\n            raise PermissionError(value)\n"
        ),
    ];
    for guard in cases {
        let found = scan(&[("agent.py", &agent(&guard, "check(out)"))]);
        assert!(found.contains(&"ORG101".to_owned()), "{guard}: {found:?}");
    }
    // The bare call has to dominate the sink: called on one branch only, it does not.
    let found = scan(&[("agent.py", &agent(&deny(), "if topic:\n        check(out)"))]);
    assert!(found.contains(&"ORG101".to_owned()), "{found:?}");
}
