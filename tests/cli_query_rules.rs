//! Integration tests for custom rules in the query format
//! (`docs/development/custom-rules-query.md`). Each test drives the built
//! `agentcanary` binary against a temporary project whose scan root holds an
//! `agentcanary-rules.yaml`.
//!
//! The fixture is the corpus shape of `AGL101`: model output flows into a
//! `subprocess.run` shell command, so the flow a query reads exists on the
//! sink line, and every resolved call of the file is in the `calls` list.

use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

/// Path to the built binary, provided by Cargo for integration tests.
const BIN: &str = env!("CARGO_BIN_EXE_agentcanary");

/// The analyzed file: model output flows into a shell command.
const SHELL_SOURCE: &str = r#"import subprocess

from agents import Agent, Runner

research_agent = Agent(name="researcher")


async def run(topic: str) -> None:
    result = await Runner.run(research_agent, topic)
    subprocess.run(["bash", "-c", f"grep {result.final_output} /var/log/app.log"], check=True)
"#;

/// Runs `agentcanary <args>` in `dir` and captures exit code, stdout, stderr.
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

/// A project: the analyzed file plus, when given, a rule file.
fn project(rules: Option<&str>) -> TempDir {
    let dir = TempDir::new().expect("temp dir");
    fs::write(dir.path().join("app.py"), SHELL_SOURCE).expect("write app.py");
    if let Some(rules) = rules {
        fs::write(dir.path().join("agentcanary-rules.yaml"), rules).expect("write rules file");
    }
    dir
}

/// The scan's findings as JSON, one scan over the project root.
fn findings(dir: &Path, args: &[&str]) -> Vec<serde_json::Value> {
    let mut all = vec!["check", "--format", "json"];
    all.extend_from_slice(args);
    let output = run(dir, &all);
    assert!(
        output.code == 0 || output.code == 1,
        "stdout: {} stderr: {}",
        output.stdout,
        output.stderr
    );
    let parsed: serde_json::Value = serde_json::from_str(&output.stdout).expect("valid JSON");
    parsed["findings"].as_array().expect("findings").clone()
}

/// The one finding of rule `id`, or a panic naming the test.
fn finding_of(all: &[serde_json::Value], id: &str) -> serde_json::Value {
    all.iter()
        .find(|finding| finding["rule_id"].as_str() == Some(id))
        .cloned()
        .unwrap_or_else(|| panic!("no {id} finding in {all:?}"))
}

/// A rule with `origin` and `sink` produces a finding at the sink.
#[test]
fn origin_and_sink_query_finds_the_flow() {
    let dir = project(Some(
        r#"rules:
  - id: ORG010
    name: Shell from model output
    severity: high
    message: "value from {origin} reaches {sink} at {location}"
    where: >
      flows.any(f,
        f.origin == "model-output"
        and f.sink == "shell")
"#,
    ));
    let all = findings(dir.path(), &["."]);
    let finding = finding_of(&all, "ORG010");
    assert_eq!(finding["severity"], "high");
    assert_eq!(
        finding["start"]["line"], 10,
        "the finding sits on the sink: {finding:?}"
    );
    assert!(
        finding["message"]
            .as_str()
            .expect("message")
            .contains("value from model-output reaches shell"),
        "the message is filled: {finding:?}"
    );
    assert_eq!(run(dir.path(), &["check", "."]).code, 1);
}

/// A condition the model cannot satisfy produces no finding.
#[test]
fn unsatisfiable_condition_reports_nothing() {
    let dir = project(Some(
        r#"rules:
  - id: ORG010
    name: No such flow
    message: "never"
    where: >
      flows.any(f, f.origin == "user-input")
"#,
    ));
    let all = findings(dir.path(), &["."]);
    assert!(
        !all.iter()
            .any(|finding| finding["rule_id"].as_str() == Some("ORG010")),
        "an unsatisfiable query reports nothing: {all:?}"
    );
    assert_eq!(
        run(dir.path(), &["check", "."]).code,
        0,
        "no built-in finding on the fixture"
    );
}

/// `.none` holds when no element meets the condition, and fails when one
/// does.
#[test]
fn none_quantifier_holds_and_fails() {
    let dir = project(Some(
        r#"rules:
  - id: ORG010
    name: No parameterized call
    message: "none matched"
    where: >
      calls.none(c, c.path == "db.execute_params")
      and flows.any(f, f.origin == "model-output" and f.sink == "shell")
"#,
    ));
    let all = findings(dir.path(), &["."]);
    assert!(
        all.iter()
            .any(|finding| finding["rule_id"].as_str() == Some("ORG010")),
        "no call goes through db.execute_params, so none holds: {all:?}"
    );

    let excluding = project(Some(
        r#"rules:
  - id: ORG010
    name: No such call
    message: "never"
    where: >
      calls.none(c, c.path contains "subprocess")
"#,
    ));
    let all = findings(excluding.path(), &["."]);
    assert!(
        !all.iter()
            .any(|finding| finding["rule_id"].as_str() == Some("ORG010")),
        "a call with that path exists, so none fails: {all:?}"
    );
}

/// A counted call list works through `none`'s negation and `contains`.
#[test]
fn count_and_contains_find_the_calls() {
    let dir = project(Some(
        r#"rules:
  - id: ORG010
    name: Call counted
    message: "counted"
    where: >
      flows.any(f,
        f.sink == "shell"
        and not calls.none(c, c.path contains "subprocess.run"))
"#,
    ));
    let all = findings(dir.path(), &["."]);
    assert!(
        all.iter()
            .any(|finding| finding["rule_id"].as_str() == Some("ORG010")),
        "the counted call exists: {all:?}"
    );
}

/// `not` and parentheses group as usual.
#[test]
fn not_and_parentheses_group() {
    let dir = project(Some(
        r#"rules:
  - id: ORG010
    name: Negated
    message: "negated"
    where: >
      flows.any(f, (f.sink == "shell" or f.sink == "sql")
        and not calls.none(c, c.sink == "shell"))
"#,
    ));
    let all = findings(dir.path(), &["."]);
    assert!(
        all.iter()
            .any(|finding| finding["rule_id"].as_str() == Some("ORG010")),
        "the parenthesized group matches the shell flow: {all:?}"
    );

    let inverted = project(Some(
        r#"rules:
  - id: ORG010
    name: Inverted
    message: "never"
    where: >
      not flows.any(f, f.sink == "shell")
"#,
    ));
    let all = findings(inverted.path(), &["."]);
    assert!(
        !all.iter()
            .any(|finding| finding["rule_id"].as_str() == Some("ORG010")),
        "negating the whole quantifier over a real flow is false: {all:?}"
    );
}

/// An unknown name is a configuration error: exit 2 with the file, rule and
/// field named.
#[test]
fn unknown_name_exits_two() {
    let dir = project(Some(
        r#"rules:
  - id: ORG010
    name: Unknown list
    message: "no"
    where: >
      things.any(t, t.x == "y")
"#,
    ));
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 2, "stdout: {}", output.stdout);
    assert!(
        output.stderr.contains("agentcanary-rules.yaml")
            && output.stderr.contains("ORG010")
            && output.stderr.contains("where"),
        "the error names the file, the rule and the field: {}",
        output.stderr
    );
}

/// An unknown field names the element and its known fields.
#[test]
fn unknown_field_exits_two() {
    let dir = project(Some(
        r#"rules:
  - id: ORG010
    name: Unknown field
    message: "no"
    where: >
      flows.any(f, f.frobnicate == "y")
"#,
    ));
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 2, "stdout: {}", output.stdout);
    assert!(
        output.stderr.contains("frobnicate") && output.stderr.contains("a flow"),
        "the error names the field: {}",
        output.stderr
    );
}

/// An order comparison on a number reads a flow position.
#[test]
fn number_comparison_matches() {
    let dir = project(Some(
        r#"rules:
  - id: ORG010
    name: Position
    message: "positional"
    where: >
      flows.any(f, f.start >= 0 and f.end > 0 and f.sink == "shell")
"#,
    ));
    let all = findings(dir.path(), &["."]);
    assert!(
        all.iter()
            .any(|finding| finding["rule_id"].as_str() == Some("ORG010")),
        "the flow position is a number at least zero: {all:?}"
    );
}

/// A query finding appears in JSON and SARIF with its rule id and message.
#[test]
fn query_finding_appears_in_json_and_sarif() {
    let dir = project(Some(
        r#"rules:
  - id: ORG010
    name: Shell from model output
    message: "query matched"
    where: >
      flows.any(f, f.origin == "model-output" and f.sink == "shell")
"#,
    ));
    let all = findings(dir.path(), &["."]);
    let finding = finding_of(&all, "ORG010");
    assert_eq!(finding["message"], "query matched");
    assert!(finding["fingerprint"].as_str().is_some());

    let sarif = run(dir.path(), &["check", "--format", "sarif", "."]);
    assert_eq!(sarif.code, 1);
    let parsed: serde_json::Value = serde_json::from_str(&sarif.stdout).expect("valid SARIF");
    let results = parsed["runs"][0]["results"]
        .as_array()
        .expect("results")
        .clone();
    assert!(
        results
            .iter()
            .any(|result| result["ruleId"].as_str() == Some("ORG010")),
        "SARIF carries the query finding: {results:?}"
    );
}

/// A placeholder the query cannot fill is a configuration error.
#[test]
fn unfilled_placeholder_exits_two() {
    let dir = project(Some(
        r#"rules:
  - id: ORG010
    name: Placeholder without list
    message: "hello {origin}"
    where: >
      guardrails.any(g, g.framework == "openai")
"#,
    ));
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 2, "stdout: {}", output.stdout);
    assert!(
        output.stderr.contains("message") && output.stderr.contains("origin"),
        "the error names the message field and the placeholder: {}",
        output.stderr
    );
}

/// Without a rule file the scan reports exactly the built-in findings, and
/// two scans over the same project agree.
#[test]
fn no_rule_file_keeps_the_builtin_report() {
    let first = project(None);
    let second = project(None);
    let a = run(first.path(), &["check", "--format", "json", "."]);
    let b = run(second.path(), &["check", "--format", "json", "."]);
    assert_eq!(a.stdout, b.stdout, "two scans without a rule file agree");
    assert_eq!(a.code, b.code);
    assert_eq!(a.code, 0, "no built-in rule fires on the fixture");
}

#[test]
fn disabled_query_rule_does_not_report() {
    let dir = project(Some(
        r#"rules:
  - id: ORG010
    name: Disabled
    message: disabled
    enabled: false
    where: 'flows.any(f, f.origin == "model-output")'
"#,
    ));
    let all = findings(dir.path(), &["."]);
    assert!(!all.iter().any(|finding| finding["rule_id"] == "ORG010"));
}

#[test]
fn query_confidence_is_reported_and_filtered() {
    let dir = project(Some(
        r#"rules:
  - id: ORG010
    name: High confidence
    message: matched
    confidence: high
    where: 'flows.any(f, f.origin == "model-output")'
"#,
    ));
    let all = findings(dir.path(), &["--min-confidence", "high", "."]);
    assert_eq!(finding_of(&all, "ORG010")["confidence"], "high");
}

#[test]
fn invalid_query_confidence_and_enabled_are_errors() {
    for (field, value) in [("confidence", "certain"), ("enabled", "maybe")] {
        let rules = format!(
            "rules:\n  - id: ORG010\n    name: Invalid\n    message: matched\n    {field}: {value}\n    where: 'flows.any(f, f.origin == \"model-output\")'\n"
        );
        let dir = project(Some(&rules));
        let output = run(dir.path(), &["check", "."]);
        assert_eq!(output.code, 2, "field {field}: {}", output.stderr);
        assert!(output.stderr.contains(field));
    }
}

/// Built-in rules report their real lifecycle in `rules` and `explain`.
#[test]
fn preview_rules_report_preview_lifecycle() {
    let dir = project(None);
    let preview = [
        "AGL107", "AGL205", "AGL206", "AGL304", "AGL305", "AGL306", "AGL307", "AGL308", "AGL401",
        "AGL405", "AGL406", "AGL407", "AGL408", "AGL409", "AGL412", "AGL413", "AGL414", "AGL415",
        "AGL416", "AGL417", "AGL419", "AGL420", "AGL422", "AGL425", "AGL502", "AGL507", "AGL604",
        "AGL701", "AGL702", "AGL605", "AGL606", "AGL607", "AGL608", "AGL609", "AGL704", "AGL705",
        "AGL706",
    ];

    let explain = run(dir.path(), &["explain", "AGL107"]);
    assert_eq!(explain.code, 0);
    assert!(
        explain.stdout.contains("lifecycle: preview"),
        "{}",
        explain.stdout
    );
    let stable = run(dir.path(), &["explain", "AGL202"]);
    assert!(
        stable.stdout.contains("lifecycle: stable"),
        "{}",
        stable.stdout
    );

    let rules = run(dir.path(), &["rules"]);
    assert_eq!(rules.code, 0);
    for line in rules.stdout.lines() {
        let is_preview = preview.iter().any(|id| line.contains(id));
        if is_preview {
            assert!(line.contains("preview"), "{line}");
        } else if line.contains("AGL") {
            assert!(!line.contains("preview"), "{line}");
        }
    }
    for id in preview {
        assert!(
            rules
                .stdout
                .lines()
                .any(|l| l.contains(id) && l.contains("preview")),
            "{id}"
        );
    }
}
