//! End-to-end: spec `propagators` keep model output through known calls, `sanitizers` clear
//! it, and an unknown call still kills it (provisional default `unknown_calls: kill`).

mod common;
use std::{fs, process::Command};

fn rules(body: &str) -> Vec<String> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    let source = format!(
        "import json, os, shlex, sqlite3, subprocess\nimport my_lib\nfrom openai import OpenAI\n\
         client = OpenAI()\ndef run():\n    out = client.responses.create(model='x', input='x').output_text\n{body}"
    );
    fs::write(dir.path().join("app.py"), source).expect("write project");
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
        .map(|f| f["rule_id"].as_str().expect("rule").to_owned())
        .collect()
}

fn has(body: &str, rule: &str) -> bool {
    rules(body).iter().any(|id| id == rule)
}

#[test]
fn propagators_keep_model_output() {
    for expr in [
        "str(out)",
        "\" \".join([out])",
        "\"{}\".format(out)",
        "out.strip().lower()",
        "str(out).strip()",
        "json.dumps({'a': out})",
        "list(out)[0]",
        "os.path.basename(out)",
    ] {
        assert!(
            has(
                &format!("    subprocess.run({expr}, shell=True)\n"),
                "ORG101"
            ),
            "{expr}"
        );
    }
}

#[test]
fn sanitizers_clear_model_output() {
    assert!(!has(
        "    subprocess.run('ls ' + shlex.quote(out), shell=True)\n",
        "ORG101"
    ));
    assert!(!has(
        "    sqlite3.connect('d').execute(f'SELECT * FROM t WHERE id = {int(out)}')\n",
        "ORG103"
    ));
    // Control: without the sanitizer the same SQL f-string is a finding.
    assert!(has(
        "    sqlite3.connect('d').execute(f'SELECT * FROM t WHERE id = {out}')\n",
        "ORG103"
    ));
}

#[test]
fn unknown_calls_kill_taint() {
    assert!(!has(
        "    subprocess.run(my_lib.f(out), shell=True)\n",
        "ORG101"
    ));
}
