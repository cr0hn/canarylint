//! End-to-end evidence that a logger object's methods are the log sink, like `logging.info`.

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

const SOURCE: &str = "import logging
import os
import structlog
from loguru import logger

log = logging.getLogger(__name__)
slog = structlog.get_logger()


class K:
    def __init__(self):
        self.log = logging.getLogger('k')

    def go(self):
        self.log.info('k %s', os.environ['API_KEY'])


def f():
    local = logging.getLogger('x')
    key = os.environ['API_KEY']
    local.error('k %s', key)
    log.info('k %s', key)
    slog.info('k', key=key)
    logger.warning('k {}', key)
    log.info('no secret')
";

#[test]
fn logger_receivers_are_log_sinks() {
    assert_eq!(agl203_lines(SOURCE), vec![15, 21, 22, 23, 24]);
}
