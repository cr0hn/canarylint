//! End-to-end evidence that a copy of the environment (`dict(os.environ)`) is read like the
//! environment itself: a secret only for a secret-shaped literal key.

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


def plain_key():
    env = dict(os.environ)
    log.info(env.get("MODEL"))
    log.info(env["MODEL"])


def secret_key():
    env = dict(os.environ)
    log.info(env["OPENAI_API_KEY"])


def whole_copy():
    env = dict(os.environ)
    log.info(env)
"#;

#[test]
fn a_copy_of_the_environment_is_secret_only_for_secret_keys() {
    // Lines 9 and 10 read a non-secret key; 15 reads a secret key; 20 logs the whole copy.
    assert_eq!(agl203_lines(SOURCE), vec![15, 20]);
}
