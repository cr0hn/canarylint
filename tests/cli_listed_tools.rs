//! End-to-end checks that plain functions registered by list or call form are tools
//! (`Agent(tools=[fn])`, `Tool(fn)`, `agent.tool_plain(fn)`, `function_tool(fn)`,
//! `register_function(fn, ...)`, `FunctionTool(fn)`), over `tests/frameworks/listed-tools/`.

mod common;
use std::process::Command;

/// `(rule, file name, line)` triples reported for one fixture file or directory.
fn findings(fixture: &str) -> Vec<(String, String, u64)> {
    let path = format!(
        "{}/../../tests/frameworks/listed-tools/{fixture}",
        env!("CARGO_MANIFEST_DIR")
    );
    let staged = common::stage(std::path::Path::new(&path));
    let path = staged.path().to_string_lossy().into_owned();
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--preview", "--format", "json", &path])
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
                f["path"]
                    .as_str()
                    .unwrap_or_default()
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
                f["start"]["line"].as_u64().expect("line"),
            )
        })
        .collect()
}

fn reports(fixture: &str, rule: &str, file: &str, line: u64) -> bool {
    findings(fixture).contains(&(rule.to_owned(), file.to_owned(), line))
}

#[test]
fn pydantic_tools_list_reaches_shell_and_needs_approval() {
    assert!(reports("pydantic", "ORG101", "listed_shell.py", 7));
    assert!(reports("pydantic", "AGL418", "listed_shell.py", 10));
}

#[test]
fn pydantic_unregistered_function_is_clean() {
    assert!(
        findings("pydantic")
            .iter()
            .all(|f| f.1 != "unregistered_shell.py")
    );
}

#[test]
fn pydantic_tool_constructor_and_call_form_register() {
    assert!(reports("pydantic", "AGL401", "tool_ctor_remove.py", 10));
    assert!(reports("pydantic", "ORG101", "call_form_shell.py", 9));
    assert!(reports("pydantic", "AGL418", "call_form_shell.py", 12));
}

#[test]
fn pydantic_imported_function_in_tools_list_is_a_tool() {
    assert!(reports("pydantic-xfile", "ORG101", "tools.py", 5));
    assert!(reports("pydantic-xfile", "AGL418", "agent.py", 5));
}

#[test]
fn openai_agents_tools_list_reaches_shell_and_needs_approval() {
    assert!(reports("openai", "ORG101", "listed_shell.py", 7));
    assert!(reports("openai", "AGL418", "listed_shell.py", 10));
}

#[test]
fn openai_agents_unregistered_function_is_clean() {
    assert!(
        findings("openai")
            .iter()
            .all(|f| f.1 != "unregistered_shell.py")
    );
}

#[test]
fn openai_agents_function_tool_factory_registers() {
    assert!(reports("openai", "AGL401", "factory_remove.py", 10));
}

#[test]
fn autogen_register_function_and_agent_tools_register() {
    assert!(reports(
        "autogen",
        "ORG101",
        "register_function_shell.py",
        10
    ));
    assert!(reports(
        "autogen",
        "AGL418",
        "register_function_shell.py",
        13
    ));
    assert!(reports("autogen", "ORG101", "assistant_tools_shell.py", 7));
    assert!(reports("autogen", "AGL418", "assistant_tools_shell.py", 10));
}

#[test]
fn autogen_function_tool_constructor_registers() {
    assert!(reports("autogen", "AGL401", "function_tool_remove.py", 10));
}

#[test]
fn autogen_unregistered_function_is_clean() {
    assert!(
        findings("autogen")
            .iter()
            .all(|f| f.1 != "unregistered_shell.py")
    );
}
