//! End-to-end: ORG105 reports a whole model-controlled URL (medium confidence) and credits
//! validation of that URL.

mod common;
use std::{fs, process::Command};

/// `(confidence, line)` of every ORG105 finding for `source` saved as `agent.py`.
fn agl105(source: &str) -> Vec<(String, u64)> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    fs::write(dir.path().join("agent.py"), source).expect("write project");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args([
            "check",
            "--preview",
            "--select",
            "ORG105",
            "--format",
            "json",
        ])
        .arg(dir.path())
        .output()
        .expect("run scanner");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|f| {
            (
                f["confidence"].as_str().expect("confidence").to_owned(),
                f["start"]["line"].as_u64().expect("line"),
            )
        })
        .collect()
}

const HEAD: &str =
    "import requests\nfrom pydantic_ai import Agent\n\nagent = Agent('openai:gpt-5')\n\n";

#[test]
fn allowlist_guard_suppresses_the_bare_url() {
    let found = agl105(&format!(
        "ALLOWED = {{'https://example.com/a'}}\n{HEAD}@agent.tool_plain\ndef fetch(url: str) -> str:\n    \
         if url not in ALLOWED:\n        raise ValueError(url)\n    return requests.get(url).text\n"
    ));
    assert!(found.is_empty(), "{found:?}");
}
