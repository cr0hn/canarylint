//! End-to-end: the origin of a URL argument never flows into the network response, in a leaf
//! walk of an assigned instruction value or through a helper's return summary.
use std::{fs, process::Command};

/// Every AGL301 finding (as JSON text) for `body` appended to a two-agent module.
fn agl301(body: &str) -> Vec<String> {
    let dir = tempfile::tempdir().expect("temporary project");
    let source = format!(
        "import requests\nimport httpx\nfrom pydantic_ai import Agent\n\
         helper = Agent('openai:gpt-4o')\nmentor = Agent('openai:gpt-4o')\n\
         def ident(x):\n    return x\n{body}"
    );
    fs::write(dir.path().join("agent.py"), source).expect("write project");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--format", "json", "."])
        .current_dir(dir.path())
        .output()
        .expect("run scanner");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|f| f["rule_id"] == "AGL301")
        .map(ToString::to_string)
        .collect()
}

#[test]
fn helper_fetch_reports_external_content_once() {
    for fetch in [
        "requests.get(url).text",
        "requests.get(url).json()",
        "httpx.get(url).text",
    ] {
        let found = agl301(&format!(
            "def fetch(url):\n    return {fetch}\n\
             def run(q):\n    reply = helper.run_sync(q).output\n    mentor.instructions = fetch(reply)\n"
        ));
        assert_eq!(found.len(), 1, "{fetch}: {found:?}");
        assert!(found[0].contains("external content"), "{fetch}: {found:?}");
    }
}

#[test]
fn inline_fetch_reports_external_content_once() {
    let found = agl301(
        "def run(q):\n    reply = helper.run_sync(q).output\n    \
         mentor.instructions = requests.get(reply).text\n",
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("external content"), "{found:?}");
}

#[test]
fn passthrough_helper_still_carries_model_output() {
    let found = agl301(
        "def run(q):\n    reply = helper.run_sync(q).output\n    mentor.instructions = ident(reply)\n",
    );
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("model output"), "{found:?}");
}
