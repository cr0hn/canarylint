//! End-to-end: a smolagents `Tool.forward` parameter is model controlled, also
//! through a helper method, and reaches ORG104 / ORG105.

mod common;
use std::{fs, process::Command};

/// `(rule, line)` of every finding for `source` saved as `agent.py`.
fn findings(source: &str) -> Vec<(String, u64)> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    fs::write(dir.path().join("agent.py"), source).expect("write project");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--preview", "--format", "json"])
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
                f["rule_id"].as_str().expect("rule").to_owned(),
                f["start"]["line"].as_u64().expect("line"),
            )
        })
        .collect()
}

const TOOL: &str = "\
import requests
from smolagents import Tool


class Loader(Tool):
    name = 'load_resource'
    description = 'Load a resource.'
    inputs = {'location': {'type': 'string', 'description': 'where'}}
    output_type = 'string'

    def _get(self, where: str) -> str:
        if where.startswith('http'):
            return requests.get(where, timeout=5).text
        with open(where) as fh:
            return fh.read()

    def forward(self, location: str) -> str:
        return self._get(location)
";

#[test]
fn forward_parameter_reaches_network_and_filesystem_through_a_helper() {
    let found = findings(TOOL);
    assert!(found.contains(&("ORG105".to_owned(), 13)), "{found:?}");
    assert!(found.contains(&("ORG104".to_owned(), 14)), "{found:?}");
    // The `inputs` schema is the declared tool schema.
    assert!(found.iter().all(|(rule, _)| rule != "AGL303"), "{found:?}");
}

#[test]
fn same_class_without_the_smolagents_base_is_silent() {
    let found = findings(&TOOL.replace("from smolagents import Tool", "Tool = object"));
    assert!(
        found
            .iter()
            .all(|(rule, _)| rule != "ORG104" && rule != "ORG105"),
        "{found:?}"
    );
}
