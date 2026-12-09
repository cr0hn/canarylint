//! End-to-end evidence that the `spec:` section of `agentcanary-rules.yaml` extends the embedded
//! spec: user sinks, user sanitizers, `disable:` and error reporting.

use std::{fs, process::Command};

const PRELUDE: &str = "import os\nimport mydb\nfrom agents import Agent, Runner\n\
from sanitizers import my_sanitize\n\nagent = Agent(name='a')\n\n\n\
async def run(topic):\n    result = await Runner.run(agent, topic)\n    out = result.final_output\n    key = os.environ['OPENAI_API_KEY']\n";

/// Scans a project with `body` as the function body and `rules` as its rule file; returns
/// the exit code, the rule ids found and stderr.
fn scan(body: &str, rules: Option<&str>) -> (i32, Vec<String>, String) {
    let dir = tempfile::tempdir().expect("temporary project");
    let body = body.replace('\n', "\n    ");
    fs::write(
        dir.path().join("agent.py"),
        format!("{PRELUDE}    {body}\n"),
    )
    .expect("agent");
    if let Some(rules) = rules {
        fs::write(dir.path().join("agentcanary-rules.yaml"), rules).expect("rules");
    }
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--format", "json"])
        .arg(dir.path())
        .output()
        .expect("scan");
    let ids = serde_json::from_slice::<serde_json::Value>(&output.stdout)
        .ok()
        .and_then(|report| {
            report["findings"].as_array().map(|findings| {
                findings
                    .iter()
                    .map(|f| f["rule_id"].as_str().unwrap_or("").to_owned())
                    .collect()
            })
        })
        .unwrap_or_default();
    (
        output.status.code().unwrap_or(-1),
        ids,
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn malformed_entry_exits_two_naming_file_and_id() {
    let rules = "spec:\n  sinks:\n    - { id: broken.sink, call: mydb.run, kind: nonsense }\n";
    let (code, _, err) = scan("mydb.run(out)", Some(rules));
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("agentcanary-rules.yaml"), "{err}");
    assert!(err.contains("broken.sink"), "{err}");
}

#[test]
fn disabling_an_unknown_id_exits_two() {
    let (code, _, err) = scan("pass", Some("spec:\n  disable: [no.such.id]\n"));
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("no.such.id"), "{err}");
}

fn has(ids: &[String], rule: &str) -> bool {
    ids.iter().any(|id| id == rule)
}

const MYDB_SINK: &str = "spec:
  sinks:
    - id: mydb.run
      call: mydb.run
      kind: model-request
      arg: { pos: 0 }
";

#[test]
fn user_sink_reports_a_secret() {
    let (_, without, _) = scan("mydb.run(f'call {key}')", None);
    assert!(!has(&without, "AGL202"), "{without:?}");
    let (code, ids, err) = scan("mydb.run(f'call {key}')", Some(MYDB_SINK));
    assert_eq!(code, 1, "{err}");
    assert!(has(&ids, "AGL202"), "{ids:?}");
}

#[test]
fn user_sanitizer_removes_the_finding() {
    let rules = format!(
        "{MYDB_SINK}  sanitizers:\n    - {{ id: mine, call: sanitizers.my_sanitize, clears: all }}\n"
    );
    let (_, ids, err) = scan("mydb.run(f'call {my_sanitize(key)}')", Some(&rules));
    assert!(!has(&ids, "AGL202"), "{ids:?} {err}");
    // The sanitizer is what removes it: an unsanitized call still reports.
    let (_, ids, _) = scan("mydb.run(f'call {key}')", Some(&rules));
    assert!(has(&ids, "AGL202"), "{ids:?}");
}

#[test]
fn same_id_replaces_a_builtin_sink() {
    // Re-declaring the builtin `shell.os` as a model-request sink turns a call that was
    // silent (no rule reports shell sinks) into an AGL202 finding.
    let (_, ids, _) = scan("os.system(f'call {key}')", None);
    assert!(!has(&ids, "AGL202"), "{ids:?}");
    let rules = "spec:\n  sinks:\n    - { id: shell.os, call: os.system, kind: model-request }\n";
    let (_, ids, err) = scan("os.system(f'call {key}')", Some(rules));
    assert!(has(&ids, "AGL202"), "{ids:?} {err}");
}
