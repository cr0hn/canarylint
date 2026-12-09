//! End-to-end: the real binary over the MCP fixtures in `tests/frameworks/mcp/`.

mod common;
use std::{fs, path::Path, process::Command};

/// Rule ids reported for one fixture (preview rules on).
fn scan(fixture: &str) -> Vec<String> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/frameworks/mcp")
        .join(format!("{fixture}.py"));
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    fs::copy(&source, dir.path().join("app.py")).expect("copy fixture");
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
        .map(|f| f["rule_id"].as_str().expect("rule").to_owned())
        .collect()
}

#[test]
fn fastmcp_tool_parameter_reaching_a_shell_is_reported() {
    let found = scan("tool_to_shell");
    assert!(found.iter().any(|f| f == "ORG101"), "got {found:?}");
}

#[test]
fn fastmcp_tool_parameter_reaching_open_is_reported() {
    let found = scan("tool_to_open");
    assert!(found.iter().any(|f| f == "ORG104"), "got {found:?}");
}

#[test]
fn fastmcp_tool_with_fixed_command_is_clean() {
    let found = scan("tool_fixed_command");
    assert!(
        !found.iter().any(|f| f == "ORG101" || f == "ORG104"),
        "got {found:?}"
    );
}

/// Findings `(rule, message)` for one fixture next to extra project files (a lockfile pin).
fn scan_with(fixture: &str, extra: &[(&str, &str)]) -> Vec<(String, String)> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/frameworks/mcp")
        .join(format!("{fixture}.py"));
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    fs::copy(&source, dir.path().join("app.py")).expect("copy fixture");
    for (name, text) in extra {
        fs::write(dir.path().join(name), text).expect("write extra file");
    }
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
        .map(|f| {
            (
                f["rule_id"].as_str().expect("rule").to_owned(),
                f["message"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

fn has(found: &[(String, String)], rule: &str, needle: &str) -> bool {
    found.iter().any(|(r, m)| r == rule && m.contains(needle))
}

#[test]
fn stdio_server_inheriting_the_whole_environment_is_reported() {
    let found = scan_with("stdio_env_leak", &[]);
    assert!(has(&found, "AGL412", "environment"), "got {found:?}");
}

#[test]
fn lowlevel_call_tool_arguments_reaching_a_shell_are_reported() {
    let pin = [("requirements.txt", "mcp==1.30.0\n")];
    let found = scan_with("lowlevel_call_tool", &pin);
    assert!(found.iter().any(|(r, _)| r == "ORG101"), "got {found:?}");
}

/// Rule ids reported for one `StdioServerParameters(command=...)` project with a config file.
fn scan_with_policy(config_name: &str, config: &str, command: &str) -> Vec<String> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    let source = format!(
        "from mcp.client.stdio import StdioServerParameters\n\n\
         params = StdioServerParameters(command=\"{command}\", args=[\"some-server\"])\n"
    );
    fs::write(dir.path().join("app.py"), source).expect("write source");
    if !config.is_empty() {
        fs::write(dir.path().join(config_name), config).expect("write config");
    }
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
        .map(|f| f["rule_id"].as_str().expect("rule").to_owned())
        .collect()
}

#[test]
fn command_outside_the_configured_allowlist_is_reported() {
    let found = scan_with_policy(
        "agentcanary.toml",
        "[mcp]\nallowed-commands = [\"uvx\"]\n",
        "npx",
    );
    assert!(found.iter().any(|f| f == "AGL402"), "got {found:?}");
    assert!(found.iter().any(|f| f == "AGL404"), "got {found:?}");
}

#[test]
fn command_inside_the_configured_allowlist_is_clean() {
    let found = scan_with_policy(
        "pyproject.toml",
        "[tool.agentcanary.mcp]\nallowed-commands = [\"uvx\", \"npx\"]\n",
        "npx",
    );
    assert!(
        !found.iter().any(|f| f == "AGL402" || f == "AGL404"),
        "got {found:?}"
    );
}

#[test]
fn no_allowlist_configured_stays_silent() {
    let found = scan_with_policy("agentcanary.toml", "", "npx");
    assert!(
        !found.iter().any(|f| f == "AGL402" || f == "AGL404"),
        "got {found:?}"
    );
}
