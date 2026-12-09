//! End-to-end evidence that a literal-keyed dict entry and a positional tuple target carry only
//! their own origins, and that anything not statically known keeps the union.

mod common;

use std::{fs, process::Command};

fn agl203_lines(source: &str) -> Vec<u64> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    fs::write(dir.path().join("app.py"), source).expect("app");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--format", "json"])
        .arg(dir.path())
        .output()
        .expect("scan");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    let mut lines: Vec<u64> = report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|f| f["rule_id"] == "ORG203")
        .map(|f| f["start"]["line"].as_u64().expect("line"))
        .collect();
    lines.sort_unstable();
    lines
}

const SOURCE: &str = r#"import logging
import os

log = logging.getLogger(__name__)


def pairs():
    key, model = os.environ["OPENAI_API_KEY"], "gpt-4"
    log.info(model)
    log.info(key)


def swapped():
    a, b = "x", os.environ["OPENAI_API_KEY"]
    a, b = b, a
    log.info(a)
    log.info(b)


def display():
    cfg = {"key": os.environ["OPENAI_API_KEY"], "model": "gpt-4"}
    log.info(cfg["model"])
    log.info(cfg.get("model"))
    log.info(cfg["key"])
    log.info(cfg.get("key"))


def stores(name):
    cfg = {"model": "gpt-4"}
    cfg["api"] = os.environ["OPENAI_API_KEY"]
    log.info(cfg["model"])
    log.info(cfg["api"])
    cfg[name] = os.environ["OPENAI_API_KEY"]
    log.info(cfg["model"])


def merged():
    a = {"key": os.environ["OPENAI_API_KEY"]}
    b = {**a, "model": "m"}
    log.info(b["model"])
    log.info(b["key"])


def unknown(cfg):
    log.info(cfg["model"])
    both = {"key": os.environ["OPENAI_API_KEY"], **cfg}
    log.info(both["model"])
"#;

#[test]
fn literal_keys_and_tuple_targets_are_tracked_one_by_one() {
    // Findings: 10 key, 16 a (secret after the swap), 24 and 25 cfg key, 32 stored api,
    // 34 model after a store under an unknown key, 41 merged key, 47 `**cfg` is opaque.
    let lines = agl203_lines(SOURCE);
    assert_eq!(lines, vec![10, 16, 24, 25, 32, 34, 41, 47], "{lines:?}");
}
