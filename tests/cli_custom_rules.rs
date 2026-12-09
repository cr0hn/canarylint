//! Integration tests for custom rules in the pattern format
//! (`docs/development/custom-rules-format.md`). Each test drives the built
//! `agentcanary` binary against a temporary project whose scan root holds an
//! `agentcanary-rules.yaml`.
//!
//! The fixture is the corpus shape of `AGL101`: model output flows into a
//! `subprocess.run` shell command, so the flow a pattern rule matches exists
//! on the sink line.

use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

/// Path to the built binary, provided by Cargo for integration tests.
const BIN: &str = env!("CARGO_BIN_EXE_agentcanary");

/// A file where model output reaches a shell command sink.
const SHELL_SOURCE: &str = concat!(
    "import subprocess\n",
    "\n",
    "from agents import Agent, Runner\n",
    "\n",
    "research_agent = Agent(name=\"researcher\")\n",
    "\n",
    "\n",
    "async def run(topic: str) -> None:\n",
    "    result = await Runner.run(research_agent, topic)\n",
    "    subprocess.run([\"bash\", \"-c\", f\"grep {result.final_output} /var/log/app.log\"], \
check=True)\n",
);

/// A file with no dangerous flow at all.
const CLEAN_SOURCE: &str = "print(\"hello\")\n";

/// A rule in the common shape: one origin, one sink.
const SHELL_RULE: &str = r#"rules:
  - id: ORG001
    name: No shell from model output
    message: "model answer reaches a shell command at {location} (origin {origin}, sink {sink})"
    match:
      origin: model-output
      sinks: [shell]
"#;

/// A scan's exit code, stdout and stderr.
struct Output {
    code: i32,
    stdout: String,
    stderr: String,
}

/// Runs `agentcanary <args>` in `dir`.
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

/// Builds a project: a rule file and the given Python sources.
fn project(rules: &str, sources: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new().expect("temp dir");
    fs::write(dir.path().join("agentcanary-rules.yaml"), rules).expect("write rules file");
    for (name, text) in sources {
        fs::write(dir.path().join(name), text).expect("write source file");
    }
    dir
}

/// The findings of a JSON scan in `dir`.
fn json_findings(dir: &Path, args: &[&str]) -> Vec<serde_json::Value> {
    let mut full = vec!["check", "--format", "json"];
    full.extend_from_slice(args);
    let output = run(dir, &full);
    let parsed: serde_json::Value =
        serde_json::from_str(&output.stdout).expect("report is valid JSON");
    parsed["findings"]
        .as_array()
        .expect("findings array")
        .clone()
}

/// Finds one finding by rule id.
fn finding_of<'a>(findings: &'a [serde_json::Value], rule_id: &str) -> &'a serde_json::Value {
    findings
        .iter()
        .find(|finding| finding["rule_id"].as_str() == Some(rule_id))
        .unwrap_or_else(|| panic!("no finding {rule_id} in {findings:?}"))
}

/// A rule with origin and sinks produces a finding on a file that has the
/// flow and not on one that has not.
#[test]
fn origin_and_sinks_rule_hits_only_the_flow_file() {
    let dir = project(
        SHELL_RULE,
        &[("app.py", SHELL_SOURCE), ("clean.py", CLEAN_SOURCE)],
    );
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 1, "stdout: {}", output.stdout);
    let findings = json_findings(dir.path(), &["."]);
    let org = findings
        .iter()
        .find(|finding| finding["rule_id"].as_str() == Some("ORG001"))
        .expect("custom finding reported");
    assert_eq!(org["path"], "app.py");
    assert_eq!(org["start"]["line"], 10, "custom finding: {org}");
    assert!(
        !json_findings(dir.path(), &["."])
            .iter()
            .any(|finding| finding["path"] == "clean.py" && finding["rule_id"] == "ORG001"),
        "the clean file never reports the custom rule"
    );
}

/// `flows` restricts the rule to the given kinds only.
#[test]
fn flows_filter_restricts_the_match() {
    let restricts = r#"rules:
  - id: ORG002
    name: Not a return flow
    message: "restricted {location}"
    match:
      origin: model-output
      sinks: [shell]
      flows: [function-return]
"#;
    let dir = project(restricts, &[("app.py", SHELL_SOURCE)]);
    let findings = json_findings(dir.path(), &["."]);
    assert!(
        !findings
            .iter()
            .any(|finding| finding["rule_id"].as_str() == Some("ORG002")),
        "the flow travels directly, not by return: {findings:?}"
    );
    // The same rule without the restriction matches.
    let all_kinds = r#"rules:
  - id: ORG003
    name: Any kind
    message: "any {location}"
    match:
      origin: model-output
      sinks: [shell]
"#;
    let open_dir = project(all_kinds, &[("app.py", SHELL_SOURCE)]);
    let findings = json_findings(open_dir.path(), &["."]);
    assert!(
        findings
            .iter()
            .any(|finding| finding["rule_id"].as_str() == Some("ORG003")),
        "without the flows filter the flow matches: {findings:?}"
    );
}

/// `enabled: false` leaves the rule loaded but silent.
#[test]
fn disabled_rule_is_silent() {
    let disabled = r#"rules:
  - id: ORG004
    name: Disabled rule
    message: "not expected"
    enabled: false
    match:
      origin: model-output
      sinks: [shell]
"#;
    let dir = project(disabled, &[("app.py", SHELL_SOURCE)]);
    let findings = json_findings(dir.path(), &["."]);
    assert!(
        !findings
            .iter()
            .any(|finding| finding["rule_id"].as_str() == Some("ORG004")),
        "a disabled rule reports nothing: {findings:?}"
    );
    // No built-in rule fires on the fixture and the disabled custom rule
    // contributes nothing, so the scan exits 0.
    assert_eq!(run(dir.path(), &["check", "."]).code, 0);
}

/// A placeholder in the message is filled from the matched flow.
#[test]
fn placeholders_are_filled() {
    let dir = project(SHELL_RULE, &[("app.py", SHELL_SOURCE)]);
    let findings = json_findings(dir.path(), &["."]);
    let message = finding_of(&findings, "ORG001")["message"]
        .as_str()
        .expect("message text");
    assert!(
        message.contains("origin model-output"),
        "origin placeholder filled: {message}"
    );
    assert!(
        message.contains("sink shell"),
        "sink placeholder filled: {message}"
    );
    assert!(
        message.contains("at app.py:10:5"),
        "location placeholder filled: {message}"
    );
    // Nothing raw survives the fill.
    assert!(
        !message.contains("{origin}"),
        "raw placeholder left: {message}"
    );
}

/// A rule id that starts with `AGL` is a configuration error: exit 2.
#[test]
fn reserved_prefix_id_exits_two() {
    let reserved = r#"rules:
  - id: AGL900
    name: Reserved
    message: "reserved for built-ins"
    match:
      origin: model-output
      sinks: [shell]
"#;
    let dir = project(reserved, &[("app.py", SHELL_SOURCE)]);
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 2, "stdout: {}", output.stdout);
    assert!(
        output.stderr.contains("AGL"),
        "the error names the id: {}",
        output.stderr
    );
}

/// An unknown field inside `match` is a configuration error: exit 2.
#[test]
fn unknown_match_field_exits_two() {
    let unknown = r#"rules:
  - id: ORG005
    name: Unknown field
    message: "never reported"
    match:
      origin: model-output
      sinks: [shell]
      origim: model-output
"#;
    let dir = project(unknown, &[("app.py", SHELL_SOURCE)]);
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 2, "stdout: {}", output.stdout);
    assert!(
        output.stderr.contains("match.origim"),
        "the error names the field: {}",
        output.stderr
    );
}

/// A rule without `id` is a configuration error: exit 2.
#[test]
fn missing_id_exits_two() {
    let missing = r#"rules:
  - name: No id
    message: "never reported"
    match:
      origin: model-output
      sinks: [shell]
"#;
    let dir = project(missing, &[("app.py", SHELL_SOURCE)]);
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 2, "stdout: {}", output.stdout);
    assert!(
        output.stderr.contains("id"),
        "the error names the field: {}",
        output.stderr
    );
}

/// A custom finding appears in the JSON and the SARIF machine formats.
#[test]
fn custom_finding_in_json_and_sarif() {
    let dir = project(SHELL_RULE, &[("app.py", SHELL_SOURCE)]);
    let json = json_findings(dir.path(), &["."]);
    assert_eq!(
        finding_of(&json, "ORG001")["start"]["line"],
        10,
        "json carries the finding"
    );
    let output = run(dir.path(), &["check", "--format", "sarif", "."]);
    let parsed: serde_json::Value =
        serde_json::from_str(&output.stdout).expect("SARIF is valid JSON");
    let results = parsed["runs"][0]["results"]
        .as_array()
        .expect("SARIF results");
    assert!(
        results
            .iter()
            .any(|result| result["ruleId"].as_str() == Some("ORG001")),
        "SARIF carries the finding: {results:?}"
    );
    let rules = parsed["runs"][0]["tool"]["driver"]["rules"]
        .as_array()
        .expect("SARIF rules table");
    assert!(
        rules
            .iter()
            .any(|rule| rule["id"].as_str() == Some("ORG001")),
        "the SARIF rules table lists the custom rule: {rules:?}"
    );
}

/// `--select` keeps and drops custom findings like any finding.
#[test]
fn select_applies_to_custom_rules() {
    let two = r#"rules:
  - id: ORG010
    name: First
    message: "first {location}"
    match:
      origin: model-output
      sinks: [shell]
  - id: ORG011
    name: Second
    message: "second {location}"
    match:
      origin: model-output
      sinks: [shell]
"#;
    let dir = project(two, &[("app.py", SHELL_SOURCE)]);
    let findings = json_findings(dir.path(), &["--select", "ORG010", "."]);
    assert!(
        findings
            .iter()
            .any(|finding| finding["rule_id"].as_str() == Some("ORG010")),
        "the selected custom rule reports: {findings:?}"
    );
    assert!(
        !findings
            .iter()
            .any(|finding| finding["rule_id"].as_str() == Some("ORG011")),
        "the unselected custom rule is dropped: {findings:?}"
    );
}

/// A per-file ignore disables a custom rule for the files it names.
#[test]
fn per_file_ignore_applies_to_custom_rules() {
    let config = r#"[tool.agentcanary.per-file-ignores]
"app.py" = ["ORG001"]
"#;
    let dir = project(SHELL_RULE, &[("app.py", SHELL_SOURCE)]);
    fs::write(dir.path().join("pyproject.toml"), config).expect("write config");
    let findings = json_findings(dir.path(), &["."]);
    assert!(
        !findings
            .iter()
            .any(|finding| finding["rule_id"].as_str() == Some("ORG001")),
        "the ignored file reports no custom finding: {findings:?}"
    );
    // No built-in rule fires on the fixture and the ignored custom rule
    // contributes nothing, so the scan exits 0.
    assert_eq!(run(dir.path(), &["check", "."]).code, 0);
}

/// Without a rule file the scan reports exactly what it always reported.
#[test]
fn no_rule_file_keeps_the_builtin_report() {
    let dir = TempDir::new().expect("temp dir");
    fs::write(dir.path().join("app.py"), SHELL_SOURCE).expect("write app.py");
    let output = run(dir.path(), &["check", "--format", "json", "."]);
    let parsed: serde_json::Value = serde_json::from_str(&output.stdout).expect("valid JSON");
    let ids: Vec<&str> = parsed["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter_map(|finding| finding["rule_id"].as_str())
        .collect();
    assert!(
        ids.is_empty(),
        "no custom rules, no built-in finding: {ids:?}"
    );
}

/// An inline suppression comment removes a custom finding like any finding.
#[test]
fn inline_suppression_covers_custom_findings() {
    let suppressed = SHELL_SOURCE.replace(
        "    subprocess.run",
        "    # agentcanary: ignore[ORG001] -- approved\n    subprocess.run",
    );
    let dir = project(SHELL_RULE, &[("app.py", &suppressed)]);
    let findings = json_findings(dir.path(), &["."]);
    assert!(
        !findings
            .iter()
            .any(|finding| finding["rule_id"].as_str() == Some("ORG001")),
        "the suppression removed the custom finding: {findings:?}"
    );
}

/// The `unless` list exempts the named call.
#[test]
fn unless_call_cancels_the_match() {
    let exempting = r#"rules:
  - id: ORG012
    name: Exempted call
    message: "exempt {location}"
    match:
      origin: model-output
      sinks: [shell]
    unless:
      - call: subprocess.run
"#;
    let dir = project(exempting, &[("app.py", SHELL_SOURCE)]);
    let findings = json_findings(dir.path(), &["."]);
    assert!(
        !findings
            .iter()
            .any(|finding| finding["rule_id"].as_str() == Some("ORG012")),
        "the exempt call cancels every flow: {findings:?}"
    );
}

/// `rules` lists custom rules with their ids, names and severities.
#[test]
fn rules_command_lists_custom_rules() {
    let dir = project(SHELL_RULE, &[("app.py", SHELL_SOURCE)]);
    let output = run(dir.path(), &["rules"]);
    assert!(
        output
            .stdout
            .contains("ORG001\tNo shell from model output\tmedium"),
        "custom rule listed with id, name and severity: {}",
        output.stdout
    );
}

/// The `agentcanary-rules.yaml` file is loaded from the scan root: a
/// single-file scan still finds the rule file next to the analyzed file.
#[test]
fn single_file_scan_finds_the_rule_file() {
    let dir = project(SHELL_RULE, &[("app.py", SHELL_SOURCE)]);
    let findings = json_findings(dir.path(), &["--select", "ORG001", "app.py"]);
    assert!(
        findings
            .iter()
            .any(|finding| finding["rule_id"].as_str() == Some("ORG001")),
        "the single-file scan reads the rule file: {findings:?}"
    );
}
