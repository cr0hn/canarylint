//! End-to-end: a method called on a receiver of a known class resolves to that class's spec entry
//! (network clients, LlamaIndex engines), exactly like the module-level function does.
use std::{fs, process::Command};

/// Every finding id (with its message) for `body` appended to a two-agent module.
fn findings(rule: &str, body: &str) -> Vec<String> {
    let dir = tempfile::tempdir().expect("temporary project");
    let source = format!(
        "import requests\nimport httpx\nimport aiohttp\nfrom pydantic_ai import Agent\n\
         helper = Agent('openai:gpt-4o')\nmentor = Agent('openai:gpt-4o')\n{body}"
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
        .filter(|f| f["rule_id"] == rule)
        .map(ToString::to_string)
        .collect()
}

#[test]
fn client_methods_are_external_content_like_the_module_functions() {
    for fetch in [
        "requests.get(reply).text",
        "requests.Session().get(reply).text",
        "httpx.Client().get(reply).text",
    ] {
        let found = findings(
            "AGL301",
            &format!(
                "def run(q):\n    reply = helper.run_sync(q).output\n    mentor.instructions = {fetch}\n"
            ),
        );
        assert_eq!(found.len(), 1, "{fetch}: {found:?}");
        assert!(found[0].contains("external content"), "{fetch}: {found:?}");
    }
    let found = findings(
        "AGL301",
        "def run(q):\n    reply = helper.run_sync(q).output\n    s = requests.Session()\n    mentor.instructions = s.get(reply).text\n",
    );
    assert_eq!(found.len(), 1, "{found:?}");
}

#[test]
fn unknown_receiver_get_is_not_a_fetch() {
    let found = findings(
        "AGL301",
        "def run(q, store):\n    reply = helper.run_sync(q).output\n    mentor.instructions = store.get(reply).text\n",
    );
    assert!(found.is_empty(), "{found:?}");
}
