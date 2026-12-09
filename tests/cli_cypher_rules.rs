//! Integration tests for Cypher rules (`docs/development/custom-rules-cypher.md`).
//! Each test drives the built `agentcanary` binary against a temporary
//! project whose scan root holds an `agentcanary-rules.yaml`.

use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const BIN: &str = env!("CARGO_BIN_EXE_agentcanary");

/// Model output flows into a shell command on line 10.
const SHELL_SOURCE: &str = r#"import subprocess

from agents import Agent, Runner

research_agent = Agent(name="researcher")


async def run(topic: str) -> None:
    result = await Runner.run(research_agent, topic)
    subprocess.run(["bash", "-c", f"grep {result.final_output} /var/log/app.log"], check=True)
"#;

const FLOW_RULE: &str = r#"rules:
  - id: ORG010
    name: Model output reaches a shell
    severity: high
    confidence: high
    message: "{origin} reaches {sink} ({location})"
    cypher: >
      MATCH (f:Flow)
      WHERE f.origin = 'model-output' AND f.sink = 'shell'
      RETURN f AS node, f.origin AS origin, f.sink AS sink
"#;

struct Output {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run(dir: &Path, args: &[&str]) -> Output {
    let output = Command::new(BIN)
        .args(args)
        .current_dir(dir)
        .output()
        .expect("agentcanary binary runs");
    Output {
        code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn project(rules: &str) -> TempDir {
    let dir = TempDir::new().expect("temp dir");
    fs::write(dir.path().join("app.py"), SHELL_SOURCE).expect("write app.py");
    fs::write(dir.path().join("agentcanary-rules.yaml"), rules).expect("write rules file");
    dir
}

fn findings(dir: &Path, args: &[&str]) -> Vec<serde_json::Value> {
    let mut all = vec!["check", "--format", "json"];
    all.extend_from_slice(args);
    let output = run(dir, &all);
    assert_eq!(output.code, 1, "{} {}", output.stdout, output.stderr);
    let parsed: serde_json::Value = serde_json::from_str(&output.stdout).expect("valid JSON");
    parsed["findings"].as_array().expect("findings").clone()
}

#[test]
fn flow_query_reports_at_the_shell_call() {
    let dir = project(FLOW_RULE);
    let all = findings(dir.path(), &["."]);
    let finding = all
        .iter()
        .find(|f| f["rule_id"] == "ORG010")
        .unwrap_or_else(|| panic!("no ORG010 in {all:?}"));
    assert_eq!(finding["severity"], "high");
    assert_eq!(finding["path"], "app.py");
    assert_eq!(finding["start"]["line"], 10, "{finding:?}");
    assert_eq!(
        finding["message"], "model-output reaches shell (app.py:10)",
        "{finding:?}"
    );
}

#[test]
fn explicit_file_and_line_columns_locate_the_finding() {
    let dir = project(
        r#"rules:
  - id: ORG011
    name: Calls
    message: "call to {callee}"
    cypher: "MATCH (c:Call) WHERE c.sink = 'shell' RETURN c.callee AS callee, 'app.py' AS file, 10 AS line"
"#,
    );
    let all = findings(dir.path(), &["."]);
    let finding = all
        .iter()
        .find(|f| f["rule_id"] == "ORG011")
        .expect("ORG011");
    assert_eq!(finding["start"]["line"], 10);
}

#[test]
fn select_accepts_a_custom_cypher_rule_prefix() {
    let dir = project(FLOW_RULE);
    fs::write(
        dir.path().join("pyproject.toml"),
        "[tool.agentcanary]\nselect = [\"ORG\"]\n",
    )
    .expect("write pyproject");
    let all = findings(dir.path(), &["--select", "ORG", "."]);
    assert!(!all.is_empty());
    assert!(
        all.iter().all(|f| f["rule_id"] == "ORG010"),
        "only the custom rule runs: {all:?}"
    );
    // The config-file `select` path takes the same prefix.
    let all = findings(dir.path(), &["."]);
    assert!(all.iter().all(|f| f["rule_id"] == "ORG010"), "{all:?}");
}

#[test]
fn mutating_query_is_a_configuration_error() {
    let dir = project(
        r#"rules:
  - id: ORG012
    name: Writes
    message: "m"
    cypher: "CREATE (n:Bad) RETURN n"
"#,
    );
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 2, "{}", output.stderr);
    assert!(output.stderr.contains("ORG012"), "{}", output.stderr);
    assert!(
        output.stderr.contains("agentcanary-rules.yaml"),
        "{}",
        output.stderr
    );
    assert!(output.stderr.contains("read-only"), "{}", output.stderr);
}

#[test]
fn syntax_error_is_a_configuration_error() {
    let dir = project(
        r#"rules:
  - id: ORG013
    name: Broken
    message: "m"
    cypher: "MATCH (c RETURN"
"#,
    );
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 2, "{}", output.stderr);
    assert!(output.stderr.contains("ORG013"), "{}", output.stderr);
}

#[test]
fn a_row_without_location_is_a_configuration_error() {
    let dir = project(
        r#"rules:
  - id: ORG014
    name: No location
    message: "m {callee}"
    cypher: "MATCH (c:Call) RETURN c.callee AS callee"
"#,
    );
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 2, "{}{}", output.stdout, output.stderr);
    assert!(output.stderr.contains("ORG014"), "{}", output.stderr);
    assert!(output.stderr.contains("no location"), "{}", output.stderr);
}

#[test]
fn row_cap_is_reported_as_a_coverage_note() {
    // One File node repeated 1500 times is more than the cap.
    let dir = project(
        r#"rules:
  - id: ORG015
    name: Many
    message: "m"
    cypher: "UNWIND range(1, 1500) AS i MATCH (f:File) RETURN f AS node, i"
"#,
    );
    let output = run(dir.path(), &["check", "--format", "json", "."]);
    assert_eq!(output.code, 1, "{}", output.stderr);
    let parsed: serde_json::Value = serde_json::from_str(&output.stdout).expect("JSON");
    let notes = parsed["coverage"].to_string();
    assert!(notes.contains("ORG015"), "{notes}");
    let own = parsed["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|f| f["rule_id"] == "ORG015")
        .count();
    assert_eq!(own, 1000);
}
