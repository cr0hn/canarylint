//! End-to-end checks for AGL418 over `tests/frameworks/agl418/`: per framework, a tool whose
//! body runs commands, executes code, writes files or writes to a database
//! without the framework's approval is reported, and the approved or read-only twin is clean.
use std::process::Command;

fn rules(file: &str) -> Vec<String> {
    let path = format!(
        "{}/../../tests/frameworks/agl418/{file}",
        env!("CARGO_MANIFEST_DIR")
    );
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--preview", "--format", "json", &path])
        .output()
        .expect("run scanner");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|f| f["rule_id"].as_str().expect("rule").to_owned())
        .collect()
}

#[test]
fn every_framework_reports_the_unapproved_capability_and_not_the_approved_one() {
    for framework in [
        "openai",
        "pydantic",
        "langchain",
        "crewai",
        "llamaindex",
        "claude_sdk",
        "agno",
        "smolagents",
        "deepagents",
        "langchain_builtin",
        "email",
        "remote_shell",
        "browser_js",
    ] {
        let finding = rules(&format!("{framework}_finding.py"));
        assert!(
            finding.iter().any(|r| r == "AGL418"),
            "{framework}: {finding:?}"
        );
        assert!(
            !finding.iter().any(|r| r == "AGL401"),
            "{framework}: a capability is not destruction: {finding:?}"
        );
        let clean = rules(&format!("{framework}_clean.py"));
        assert!(
            !clean.iter().any(|r| r == "AGL418"),
            "{framework}: {clean:?}"
        );
    }
}

#[test]
fn a_tool_defined_by_an_mcp_server_is_out_of_scope() {
    // MCP server code is out of scope (owner, 2026-12-09): the tool is for agents.
    let found = rules("mcp_finding.py");
    assert!(!found.iter().any(|r| r == "AGL418"), "{found:?}");
}

#[test]
fn network_requests_and_creating_a_working_directory_are_not_capabilities() {
    for file in ["network_clean.py", "mkdir_clean.py"] {
        let found = rules(file);
        assert!(!found.iter().any(|r| r == "AGL418"), "{file}: {found:?}");
    }
}

#[test]
fn a_browser_script_that_is_a_constant_is_not_a_capability() {
    let found = rules("browser_js_constant_clean.py");
    assert!(!found.iter().any(|r| r == "AGL418"), "{found:?}");
}
