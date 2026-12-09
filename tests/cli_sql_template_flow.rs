//! End-to-end evidence for model output incorporated into an SQL template.

mod common;

use std::{fs, path::Path, process::Command};

fn scan(settings: &str, helper: &str) -> Vec<String> {
    scan_with_extra(settings, helper, None)
}

fn scan_with_extra(settings: &str, helper: &str, extra: Option<&str>) -> Vec<String> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    fs::write(
        dir.path().join("agent.py"),
        include_str!("sql/template_flow/agent.py"),
    )
    .expect("agent");
    fs::write(dir.path().join("retriever.py"), helper).expect("helper");
    fs::write(dir.path().join("settings.py"), settings).expect("settings");
    if let Some(extra) = extra {
        fs::write(dir.path().join("other.py"), extra).expect("extra source");
    }
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--format", "json"])
        .arg(Path::new(dir.path()))
        .output()
        .expect("scan");
    assert!(output.status.code() == Some(0) || output.status.code() == Some(1));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|f| f["rule_id"].as_str().expect("rule").to_owned())
        .collect()
}

const HELPER: &str = include_str!("sql/template_flow/retriever.py");

#[test]
fn model_output_reaches_sql_through_imported_literal_template() {
    let ids = scan(include_str!("sql/template_flow/settings.py"), HELPER);
    assert!(ids.iter().any(|id| id == "ORG103"), "{ids:?}");
}

#[test]
fn unknown_receiver_or_absent_placeholder_does_not_create_sql_flow() {
    for settings in [
        "SETTINGS = {'query_template': 'SELECT 1'}\n",
        "class Template:\n    def replace(self, old, new):\n        return 'SELECT 1'\nSETTINGS = {'query_template': Template()}\n",
        "SETTINGS = {'query_template': '{body}', 'query_template': 'SELECT 1'}\n",
    ] {
        let ids = scan(settings, HELPER);
        assert!(!ids.iter().any(|id| id == "ORG103"), "{settings}: {ids:?}");
    }
}

#[test]
fn a_visible_dictionary_mutation_invalidates_literal_inference() {
    let helper = "from settings import SETTINGS\ndef change():\n    SETTINGS['query_template'] = 'SELECT 1'\ndef collect(value, extra):\n    return SETTINGS['query_template'].replace('{body}', value)\n";
    let ids = scan("SETTINGS = {'query_template': '{body}'}\n", helper);
    assert!(!ids.iter().any(|id| id == "ORG103"), "{ids:?}");
}

#[test]
fn mutation_through_alias_invalidates_literal_inference() {
    let helper = "from settings import SETTINGS\nalias = SETTINGS\nalias['query_template'] = 'SELECT 1'\ndef collect(value, extra):\n    return SETTINGS['query_template'].replace('{body}', value)\n";
    let ids = scan("SETTINGS = {'query_template': '{body}'}\n", helper);
    assert!(!ids.iter().any(|id| id == "ORG103"), "{ids:?}");
}

#[test]
fn mutation_from_another_module_invalidates_literal_inference() {
    let helper = "import other\nfrom settings import SETTINGS\ndef collect(value, extra):\n    return SETTINGS['query_template'].replace('{body}', value)\n";
    let other = "from settings import SETTINGS as config\nconfig['query_template'] = 'SELECT 1'\n";
    let ids = scan_with_extra(
        "SETTINGS = {'query_template': '{body}'}\n",
        helper,
        Some(other),
    );
    assert!(!ids.iter().any(|id| id == "ORG103"), "{ids:?}");
}
