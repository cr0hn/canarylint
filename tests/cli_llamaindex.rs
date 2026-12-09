//! End-to-end checks of the LlamaIndex surface (tool specs, LLM-driven `eval` engines,
//! text-to-SQL, readers, workflow limits) through the real binary over
//! `tests/frameworks/llamaindex/`. Version-gated cases copy a fixture next to a pinned
//! `requirements.txt`.

mod common;
use std::{fs, process::Command};

fn scan(path: &str) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--preview", "--format", "json", path])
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

fn fixture(name: &str) -> Vec<String> {
    let path = format!(
        "{}/../../tests/frameworks/llamaindex/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let staged = common::stage(std::path::Path::new(&path));
    scan(staged.path().to_str().expect("utf-8 path"))
}

/// Rules reported for a fixture scanned in a project that pins `requirements`.
fn pinned(name: &str, requirements: &str) -> Vec<String> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    let source = format!(
        "{}/../../tests/frameworks/llamaindex/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    fs::copy(&source, dir.path().join(name)).expect("copy fixture");
    fs::write(dir.path().join("requirements.txt"), requirements).expect("pin");
    scan(dir.path().to_str().expect("utf-8 path"))
}

fn has(rules: &[String], id: &str) -> bool {
    rules.iter().any(|r| r == id)
}

#[test]
fn pandas_engine_is_flagged() {
    let rules = fixture("pandas_tool.py");
    assert!(has(&rules, "AGL107"), "{rules:?}");
}

#[test]
fn pandas_engine_from_core_depends_on_the_pinned_version() {
    let old = pinned("pandas_core_import.py", "llama-index-core==0.10.25\n");
    assert!(has(&old, "AGL107"), "full engine in 0.10.25: {old:?}");
    let stub = pinned("pandas_core_import.py", "llama-index-core==0.14.26\n");
    assert!(
        !has(&stub, "AGL107"),
        "a raising stub since 0.10.30: {stub:?}"
    );
    let unknown = fixture("pandas_core_import.py");
    assert!(
        has(&unknown, "AGL107"),
        "unpinned keeps the entry: {unknown:?}"
    );
}

#[test]
fn code_interpreter_tool_spec_has_no_approval() {
    assert!(has(&fixture("code_interpreter_tool.py"), "AGL418"));
}

#[test]
fn database_tool_spec_is_flagged_unless_narrowed_to_read_only_functions() {
    assert!(has(&fixture("database_tool_default.py"), "AGL418"));
    assert!(!has(&fixture("database_tool_narrowed.py"), "AGL418"));
}

#[test]
fn function_tool_parameter_reaches_a_shell_without_approval() {
    let rules = fixture("shell_tool.py");
    assert!(has(&rules, "ORG101"), "{rules:?}");
    assert!(has(&rules, "AGL418"), "{rules:?}");
}

#[test]
fn wait_for_event_in_the_tool_is_an_approval() {
    let rules = fixture("shell_tool_gated.py");
    assert!(has(&rules, "ORG101"), "{rules:?}");
    assert!(!has(&rules, "AGL401"), "{rules:?}");
}

#[test]
fn directory_reader_path_from_a_tool_reaches_the_filesystem() {
    assert!(has(&fixture("reader_tool.py"), "ORG104"));
}

#[test]
fn workflow_timeout_none_is_a_disabled_limit() {
    assert!(has(&fixture("workflow_timeout_none.py"), "AGL501"));
    assert!(!has(&fixture("workflow_timeout_set.py"), "AGL501"));
}

#[test]
fn workflow_agent_has_no_iteration_cap_only_in_the_pinned_old_range() {
    let old = pinned("agent_uncapped.py", "llama-index-core==0.12.30\n");
    assert!(has(&old, "AGL505"), "{old:?}");
    let new = pinned("agent_uncapped.py", "llama-index-core==0.14.26\n");
    assert!(!has(&new, "AGL505"), "{new:?}");
    let unknown = fixture("agent_uncapped.py");
    assert!(
        !has(&unknown, "AGL505"),
        "an unpinned version makes no claim: {unknown:?}"
    );
    let capped = pinned("agent_capped.py", "llama-index-core==0.12.30\n");
    assert!(!has(&capped, "AGL505"), "{capped:?}");
}
