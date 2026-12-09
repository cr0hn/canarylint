//! End-to-end: calls whose callee is picked at run time. A literal dispatch table or a
//! `getattr(self, f"prefix{x}")` resolves to its candidates; any other dynamic callee inside a
//! tool is a coverage note, not a finding.

mod common;
use std::{fs, process::Command};

const MESSAGE: &str = "tool dispatch not resolved; findings inside it may be missing";

const HEAD: &str =
    "import subprocess\nfrom mcp.server.fastmcp import FastMCP\n\nmcp = FastMCP(\"x\")\n\n";

fn run(code: &str, format: &str) -> String {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    fs::write(dir.path().join("server.py"), code).expect("write project");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--preview", "--format", format, "."])
        .current_dir(dir.path())
        .output()
        .expect("run scanner");
    String::from_utf8(output.stdout).expect("utf-8 report")
}

fn json(code: &str) -> serde_json::Value {
    serde_json::from_str(&run(code, "json")).expect("JSON report")
}

fn rules(report: &serde_json::Value) -> Vec<&str> {
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|f| f["rule_id"].as_str().expect("rule"))
        .collect()
}

fn notes(report: &serde_json::Value) -> Vec<&serde_json::Value> {
    report["coverage"]
        .as_array()
        .expect("coverage")
        .iter()
        .filter(|n| n["message"] == MESSAGE)
        .collect()
}

#[test]
fn literal_dict_table_reaches_the_shell_in_a_candidate() {
    let code = format!(
        "{HEAD}def run_it(cmd):\n    subprocess.run(cmd, shell=True)\n\ndef echo(cmd):\n    return cmd\n\n\
         HANDLERS = {{\"run\": run_it, \"echo\": echo}}\n\n\
         @mcp.tool()\ndef dispatch(op: str, cmd: str) -> str:\n    return HANDLERS[op](cmd)\n"
    );
    let report = json(&code);
    assert!(rules(&report).contains(&"ORG101"), "{report}");
    assert!(notes(&report).is_empty(), "{report}");
}

#[test]
fn dict_get_table_reaches_the_shell_in_a_candidate() {
    let code = format!(
        "{HEAD}def run_it(cmd):\n    subprocess.run(cmd, shell=True)\n\n\
         HANDLERS = {{\"run\": run_it}}\n\n\
         @mcp.tool()\ndef dispatch(op: str, cmd: str) -> str:\n    return HANDLERS.get(op)(cmd)\n"
    );
    assert!(rules(&json(&code)).contains(&"ORG101"));
}

#[test]
fn getattr_on_self_with_a_literal_prefix_reaches_the_shell() {
    let code = format!(
        "{HEAD}class Ops:\n    def handle(self, op, cmd):\n        return getattr(self, f\"do_{{op}}\")(cmd)\n\n\
         \x20   def do_run(self, cmd):\n        subprocess.run(cmd, shell=True)\n\n\
         @mcp.tool()\ndef dispatch(op: str, cmd: str) -> str:\n    return Ops().handle(op, cmd)\n"
    );
    let report = json(&code);
    assert!(rules(&report).contains(&"ORG101"), "{report}");
}

#[test]
fn unresolvable_dispatch_in_a_tool_is_a_note_not_a_finding() {
    let code = format!(
        "{HEAD}import handlers\n\n@mcp.tool()\ndef dispatch(op: str, cmd: str) -> str:\n    return getattr(handlers, op)(cmd)\n"
    );
    let report = json(&code);
    // No flow inside an unknown candidate; the model-chosen lookup itself is AGL308.
    assert_eq!(rules(&report), ["AGL308"], "{report}");
    let found = notes(&report);
    assert_eq!(found.len(), 1, "{report}");
    assert_eq!(found[0]["path"], "server.py");
    assert_eq!(found[0]["line"], 10);
    let text = run(&code, "text");
    assert!(
        text.contains(&format!("note: server.py:10 {MESSAGE}")),
        "{text}"
    );
}

#[test]
fn dispatch_outside_a_tool_and_static_calls_leave_no_note() {
    let code = format!(
        "{HEAD}def helper(op, cmd):\n    return getattr(subprocess, op)(cmd)\n\n@mcp.tool()\ndef plain(cmd: str) -> str:\n    return cmd.strip()\n"
    );
    assert!(notes(&json(&code)).is_empty());
}
