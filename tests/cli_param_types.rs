//! End-to-end checks of a server parameter typed from its callers, through the real binary over
//! `tests/frameworks/param_types/`: `def register(mcp): @mcp.tool()` registers tools when every
//! resolved caller passes a `FastMCP()` instance, directly or through a loop over a list of
//! imported tool modules.

mod common;
use std::process::Command;

fn findings(fixture: &str) -> Vec<(String, String, u64)> {
    let path = format!(
        "{}/../../tests/frameworks/param_types/{fixture}",
        env!("CARGO_MANIFEST_DIR")
    );
    let staged = common::stage(std::path::Path::new(&path));
    let path = staged.path().to_string_lossy().into_owned();
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--preview", "--format", "json", &path])
        .output()
        .expect("run scanner");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    let mut out: Vec<(String, String, u64)> = report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|f| {
            (
                f["rule_id"].as_str().expect("rule").to_owned(),
                f["path"].as_str().expect("path").to_owned(),
                f["start"]["line"].as_u64().expect("line"),
            )
        })
        .collect();
    out.sort();
    out
}

#[test]
fn tools_registered_on_a_server_parameter_typed_by_every_caller_are_analyzed() {
    let got = findings("positive");
    let shell = ("ORG101".to_owned(), "app/tools/shell.py".to_owned(), 7);
    let path = ("ORG104".to_owned(), "app/tools/files.py".to_owned(), 7);
    assert!(got.contains(&shell), "{got:?}");
    assert!(got.contains(&path), "{got:?}");
}

#[test]
fn a_parameter_one_caller_passes_another_value_is_not_typed() {
    assert_eq!(findings("negative"), Vec::new());
}
