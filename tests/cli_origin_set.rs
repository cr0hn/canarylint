//! End-to-end regressions for values that carry several origins at once.

mod common;
use std::{fs, process::Command};

const MODEL: &str = "client.responses.create(model='x', input='x').output_text";
const KEY: &str = "os.environ['OPENAI_API_KEY']";

/// Rule ids reported for `run(user)` with `body`, one entry per finding.
fn rules(body: &str) -> Vec<String> {
    scan(&format!(
        "import os\nfrom openai import OpenAI\nclient = OpenAI()\ndef run(user):\n{body}"
    ))
}

fn scan(source: &str) -> Vec<String> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    fs::write(dir.path().join("app.py"), source).expect("write project");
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
        .map(|finding| finding["rule_id"].as_str().expect("rule id").to_owned())
        .collect()
}

fn count(found: &[String], rule: &str) -> usize {
    found.iter().filter(|id| *id == rule).count()
}

#[test]
fn secret_and_model_output_reach_a_shell_in_either_order() {
    for expression in ["key + out", "out + key", "f'{key}{out}'"] {
        let found = rules(&format!(
            "    out = {MODEL}\n    key = {KEY}\n    y = {expression}\n    os.system(y)\n"
        ));
        assert_eq!(count(&found, "ORG101"), 1, "{expression}: {found:?}");
    }
}

#[test]
fn branches_supplying_different_origins_keep_the_model_output() {
    for body in [
        format!(
            "    if user:\n        v = user\n    else:\n        v = {MODEL}\n    os.system(v)\n"
        ),
        format!(
            "    if user:\n        v = {MODEL}\n    else:\n        v = user\n    os.system(v)\n"
        ),
    ] {
        let found = rules(&body);
        assert_eq!(count(&found, "ORG101"), 1, "{found:?}");
    }
}

#[test]
fn a_pure_secret_shell_command_is_not_model_output() {
    let found = rules(&format!("    key = {KEY}\n    os.system(key)\n"));
    assert_eq!(count(&found, "ORG101"), 0, "{found:?}");
}

#[test]
fn secret_sent_to_the_model_is_still_reported_when_mixed_with_model_output() {
    let found = scan(
        "import os\nfrom pydantic_ai import Agent\n\ndef handle(user):\n    bot = Agent('openai:gpt-5')\n    out = bot.run_sync('x').output\n    key = os.environ['OPENAI_API_KEY']\n    return bot.run_sync(key + out)\n",
    );
    assert_eq!(count(&found, "AGL202"), 1, "{found:?}");
}
