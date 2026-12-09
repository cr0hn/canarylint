//! End-to-end: same-file function summaries in the graph engine
//! engine-architecture.md step 17a). A helper's sink is reached with the caller's origin, and the
//! finding lands on the inner sink.

mod common;
use std::{fs, process::Command};

const HEAD: &str =
    "import shlex\nimport subprocess\nfrom openai import OpenAI\nclient = OpenAI()\n\n";
const MODEL: &str = "client.responses.create(model='x', input='x').output_text";

fn scan(code: &str) -> Vec<(String, u64)> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    fs::write(dir.path().join("app.py"), code).expect("write project");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--format", "json", "."])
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
                f["start"]["line"].as_u64().unwrap_or(0),
            )
        })
        .collect()
}

fn has(findings: &[(String, u64)], rule: &str) -> bool {
    findings.iter().any(|(id, _)| id == rule)
}

#[test]
fn helper_to_shell_is_reported_at_the_inner_sink() {
    let code = format!(
        "{HEAD}def run_it(c):\n    subprocess.run(c, shell=True)\n\ndef main():\n    out = {MODEL}\n    run_it(out)\n"
    );
    let found = scan(&code);
    // The finding is on the `subprocess.run` line inside the helper (line 7).
    assert!(found.contains(&("ORG101".to_owned(), 7)), "{found:?}");
}

#[test]
fn nested_helper_chain_reaches_the_inner_sink() {
    let code = format!(
        "{HEAD}def inner(c):\n    subprocess.run(c, shell=True)\n\ndef outer(d):\n    inner(d)\n\ndef main():\n    outer({MODEL})\n"
    );
    assert!(has(&scan(&code), "ORG101"));
}

#[test]
fn sanitizing_helper_is_clean() {
    let code = format!(
        "{HEAD}def run_it(c):\n    subprocess.run(shlex.quote(c), shell=True)\n\ndef main():\n    run_it({MODEL})\n"
    );
    assert!(!has(&scan(&code), "ORG101"));
}

#[test]
fn helper_called_only_with_constants_is_clean() {
    let code = format!(
        "{HEAD}def run_it(c):\n    subprocess.run(c, shell=True)\n\ndef main():\n    out = {MODEL}\n    print(out)\n    run_it('ls')\n"
    );
    assert!(!has(&scan(&code), "ORG101"));
}

#[test]
fn helper_returning_model_output_into_an_sql_fstring() {
    let code = format!(
        "import sqlite3\nfrom openai import OpenAI\nclient = OpenAI()\n\ndef ask():\n    return {MODEL}\n\ndef main():\n    conn = sqlite3.connect('x.db')\n    name = ask()\n    conn.execute(f\"SELECT * FROM t WHERE n = '{{name}}'\")\n"
    );
    assert!(has(&scan(&code), "ORG103"), "{:?}", scan(&code));
}

#[test]
fn recursive_helper_terminates() {
    let code = format!(
        "{HEAD}def run_it(c, n):\n    if n:\n        run_it(c, n - 1)\n    subprocess.run(c, shell=True)\n\ndef ping(c):\n    pong(c)\n\ndef pong(c):\n    ping(c)\n\ndef main():\n    out = {MODEL}\n    run_it(out, 3)\n    ping(out)\n"
    );
    assert!(has(&scan(&code), "ORG101"));
}

#[test]
fn self_method_call_reaches_the_sink() {
    let code = format!(
        "{HEAD}class Runner:\n    def run(self, c):\n        subprocess.run(c, shell=True)\n\n    def go(self):\n        out = {MODEL}\n        self.run(out)\n"
    );
    assert!(has(&scan(&code), "ORG101"));
}

#[test]
fn dynamic_dispatch_is_not_followed() {
    let code = format!(
        "{HEAD}class Runner:\n    def run(self, c):\n        subprocess.run(c, shell=True)\n\ndef main(runner):\n    out = {MODEL}\n    runner.run(out)\n"
    );
    assert!(!has(&scan(&code), "ORG101"));
}
