//! Integration tests for inline suppression: the `# agentcanary: ignore[...]`
//! comment. Each test drives the built `agentcanary` binary against a
//! temporary project.
//!
//! The fixture is the corpus shape of `AGL202`: the finding's start is the
//! `client.responses.create` sink line, so a suppression comment applies when it
//! sits on that line or directly above it.

use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

/// Path to the built binary, provided by Cargo for integration tests.
const BIN: &str = env!("CARGO_BIN_EXE_agentcanary");

/// A file where a secret reaches a model request: reports `AGL202` on the
/// `client.responses.create` line.
const SHELL_SOURCE: &str = concat!(
    "import os\n",
    "\n",
    "from openai import OpenAI\n",
    "\n",
    "client = OpenAI()\n",
    "\n",
    "\n",
    "def ask_for_help(prompt: str) -> str:\n",
    "    return client.responses.create(\n",
    "        model=\"gpt-5\",\n",
    "        max_output_tokens=512,\n",
    "        input=f\"{prompt}\\n\\nAUTH_TOKEN={os.environ['OPENAI_API_KEY']}\",\n",
    "    ).output_text\n",
);

/// The `client.responses.create` line of [`SHELL_SOURCE`], 1-based.
const SINK_LINE: usize = 9;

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

/// Replaces the `client.responses.create` line with itself plus `comment`.
fn with_comment(comment: &str) -> String {
    let sink = "    return client.responses.create(";
    SHELL_SOURCE.replace(sink, &format!("{sink}{comment}\n"))
}

/// Writes a project with one file suppressed per `comment`.
fn project(comment: &str) -> TempDir {
    let dir = TempDir::new().expect("temp dir");
    fs::write(dir.path().join("app.py"), with_comment(comment)).expect("write app.py");
    dir
}

/// The unsuppressed baseline: one `AGL202` finding, exit 1.
#[test]
fn without_suppression_the_finding_is_reported() {
    let dir = TempDir::new().expect("temp dir");
    fs::write(dir.path().join("app.py"), SHELL_SOURCE).expect("write app.py");
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 1, "stdout: {}", output.stdout);
    assert!(
        output.stdout.contains("AGL202"),
        "stdout: {}",
        output.stdout
    );
}

/// `# agentcanary: ignore[AGL202] -- reason` on the finding line.
#[test]
fn same_line_suppression_removes_the_finding() {
    let dir = project("  # agentcanary: ignore[AGL202] -- approved fixed command");
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 0, "stdout: {}", output.stdout);
    assert!(
        !output.stdout.contains("AGL202"),
        "suppressed finding is gone: {}",
        output.stdout
    );
    let json = run(dir.path(), &["check", "--format", "json", "."]);
    let parsed: serde_json::Value = serde_json::from_str(&json.stdout).expect("valid JSON");
    assert_eq!(parsed["summary"]["suppressed"], 1, "parsed: {parsed}");
    assert_eq!(
        parsed["findings"].as_array().expect("findings").len(),
        0,
        "no finding survives"
    );
}

/// The comment on the line directly above the finding line.
#[test]
fn line_above_suppression_removes_the_finding() {
    let sink = "    return client.responses.create(";
    let commented = SHELL_SOURCE.replace(
        sink,
        &format!("    # agentcanary: ignore[AGL202] -- approved fixed command\n{sink}\n"),
    );
    let dir = TempDir::new().expect("temp dir");
    fs::write(dir.path().join("app.py"), commented).expect("write app.py");
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 0, "stdout: {}", output.stdout);
    assert!(
        !output.stdout.contains("AGL202"),
        "suppressed finding is gone: {}",
        output.stdout
    );
}

/// One comment covers several ids in one bracket.
#[test]
fn several_ids_in_one_bracket_suppress() {
    let dir = project("  # agentcanary: ignore[ORG001, AGL202] -- reason for both");
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 0, "stdout: {}", output.stdout);
    assert!(
        !output.stdout.contains("AGL202"),
        "suppressed finding is gone: {}",
        output.stdout
    );
}

/// A prefix covers every rule id that starts with it.
#[test]
fn prefix_id_suppresses_the_family() {
    let dir = project("  # agentcanary: ignore[AGL2] -- reason");
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 0, "stdout: {}", output.stdout);
    assert!(
        !output.stdout.contains("AGL202"),
        "suppressed finding is gone: {}",
        output.stdout
    );
}

/// Without a bracket the comment suppresses every rule on the line.
#[test]
fn no_bracket_suppresses_every_rule() {
    let dir = project("  # agentcanary: ignore -- reviewed and approved");
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 0, "stdout: {}", output.stdout);
    assert!(
        !output.stdout.contains("AGL"),
        "suppressed finding is gone: {}",
        output.stdout
    );
}

/// A suppression comment without a reason is a configuration error: exit 2,
/// a message naming the file and the line, nothing suppressed.
#[test]
fn missing_reason_is_a_configuration_error() {
    let dir = project("  # agentcanary: ignore[AGL202]");
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 2, "stdout: {}", output.stdout);
    assert!(
        output.stderr.contains("app.py:9:"),
        "the error names the file and the line: {}",
        output.stderr
    );
    assert!(
        !output.stdout.contains("AGL"),
        "nothing is suppressed: {}",
        output.stdout
    );
}

/// A suppression that matched no finding is silent by default and reported
/// as `AGL900` only with `--warn-unused-ignores`.
#[test]
fn unused_suppression_is_reported_only_with_the_flag() {
    let commented = SHELL_SOURCE.replace(
        "def ask_for_help(prompt: str) -> str:",
        "# agentcanary: ignore[ORG001] -- unused\ndef ask_for_help(prompt: str) -> str:",
    );
    let dir = TempDir::new().expect("temp dir");
    fs::write(dir.path().join("app.py"), commented).expect("write app.py");

    let silent = run(dir.path(), &["check", "."]);
    assert_eq!(silent.code, 1, "stdout: {}", silent.stdout);
    assert!(
        !silent.stdout.contains("AGL900"),
        "unused suppression stays silent: {}",
        silent.stdout
    );

    let warned = run(dir.path(), &["check", "--warn-unused-ignores", "."]);
    assert_eq!(warned.code, 1, "stdout: {}", warned.stdout);
    assert!(
        warned.stdout.contains("AGL900"),
        "unused suppression is reported: {}",
        warned.stdout
    );
    let json = run(
        dir.path(),
        &["check", "--warn-unused-ignores", "--format", "json", "."],
    );
    let parsed: serde_json::Value = serde_json::from_str(&json.stdout).expect("valid JSON");
    let ids: Vec<&str> = parsed["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|finding| finding["rule_id"].as_str().expect("rule id"))
        .collect();
    assert!(
        ids.contains(&"AGL900") && ids.contains(&"AGL202"),
        "both the AGL900 report and the finding: {ids:?}"
    );
}

/// A `#` inside a string literal is not a comment: the string's content
/// misses no finding and never makes the scan a configuration error, even
/// without a reason.
#[test]
fn hash_inside_a_string_is_not_a_comment() {
    let sink = "    return client.responses.create(";
    let stringy = SHELL_SOURCE.replace(
        sink,
        &format!(
            "    marker = \"# agentcanary: ignore[AGL202]\"\n    note = \
'# agentcanary: ignore'\n{sink}"
        ),
    );
    let dir = TempDir::new().expect("temp dir");
    fs::write(dir.path().join("app.py"), stringy).expect("write app.py");
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 1, "stdout: {}", output.stdout);
    assert!(
        output.stdout.contains("AGL202"),
        "a string is not a suppression: {}",
        output.stdout
    );
}

/// A suppression comment in a CRLF file suppresses on the line above.
#[test]
fn crlf_file_suppression_works() {
    let multiline = with_comment("");
    let sink = "    return client.responses.create(";
    let commented = multiline.replace(
        sink,
        &format!("    # agentcanary: ignore[AGL202] -- approved fixed command\n{sink}\n"),
    );
    let dir = TempDir::new().expect("temp dir");
    fs::write(dir.path().join("app.py"), commented.replace('\n', "\r\n")).expect("write app.py");
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 0, "stdout: {}", output.stdout);
    assert!(
        !output.stdout.contains("AGL202"),
        "suppressed finding is gone: {}",
        output.stdout
    );
}

/// Machine formats leave suppressed findings out: JSON drops the finding,
/// SARIF has no result, and only the JSON summary counts them.
#[test]
fn machine_output_leaves_suppressed_findings_out() {
    let dir = project("  # agentcanary: ignore[AGL202] -- approved fixed command");
    let json = run(dir.path(), &["check", "--format", "json", "."]);
    assert_eq!(json.code, 0, "stdout: {}", json.stdout);
    let parsed: serde_json::Value = serde_json::from_str(&json.stdout).expect("valid JSON");
    assert_eq!(
        parsed["findings"].as_array().expect("findings").len(),
        0,
        "json keeps the finding out"
    );
    assert_eq!(parsed["summary"]["suppressed"], 1, "parsed: {parsed}");

    let sarif = run(dir.path(), &["check", "--format", "sarif", "."]);
    let parsed: serde_json::Value = serde_json::from_str(&sarif.stdout).expect("valid SARIF");
    let results = parsed["runs"][0]["results"]
        .as_array()
        .expect("results")
        .len();
    assert_eq!(results, 0, "sarif keeps the finding out");

    let baseline = TempDir::new().expect("temp dir");
    fs::write(baseline.path().join("app.py"), SHELL_SOURCE).expect("write app.py");
    let json = run(baseline.path(), &["check", "--format", "json", "."]);
    let parsed: serde_json::Value = serde_json::from_str(&json.stdout).expect("valid JSON");
    assert_eq!(
        parsed["summary"]["suppressed"], 0,
        "no comment, none suppressed"
    );
}

/// Suppressions apply per file: the same finding in a file without the
/// comment is still reported.
///
/// The suppressed and the unsuppressed copies differ in code shape so the
/// analyzer keeps both findings: byte-identical files collapse into one
/// model flow before suppressions are seen.
#[test]
fn suppressions_apply_per_file_not_globally() {
    let dir = TempDir::new().expect("temp dir");
    let different = SHELL_SOURCE
        .replace("import os\n", "import os\n\nALLOWED_TOPICS = {\"date\"}\n")
        .replace("gpt-5", "gpt-5-mini")
        .replace(".output_text", ".output_text.strip()");
    assert_ne!(different, SHELL_SOURCE, "the two fixtures differ");
    fs::write(
        dir.path().join("sup.py"),
        with_comment("  # agentcanary: ignore[AGL202] -- ok"),
    )
    .expect("write sup.py");
    fs::write(dir.path().join("plain.py"), different).expect("write plain.py");
    let json = run(dir.path(), &["check", "--format", "json", "."]);
    assert_eq!(json.code, 1, "stdout: {}", json.stdout);
    let parsed: serde_json::Value = serde_json::from_str(&json.stdout).expect("valid JSON");
    let paths: Vec<&str> = parsed["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|finding| finding["path"].as_str().expect("path"))
        .collect();
    assert_eq!(
        paths,
        ["plain.py"],
        "only the file without the comment: {paths:?}"
    );
    assert_eq!(parsed["summary"]["suppressed"], 1, "parsed: {parsed}");
    let _ = SINK_LINE;
}

/// Ruff-style `# noqa: AGL202` on the reported line, no reason needed.
#[test]
fn noqa_with_code_suppresses_on_the_same_line() {
    for comment in ["  # noqa: AGL202", "  # noqa: E501, AGL202", "  # noqa"] {
        let dir = project(comment);
        let output = run(dir.path(), &["check", "."]);
        assert_eq!(output.code, 0, "{comment}: {}", output.stdout);
        assert!(
            !output.stdout.contains("AGL202"),
            "{comment}: {}",
            output.stdout
        );
    }
}

/// A `noqa` for another code does nothing, and on the line above it does
/// not reach the finding (Ruff semantics).
#[test]
fn noqa_for_other_code_or_line_above_does_not_suppress() {
    let dir = project("  # noqa: E501");
    assert_eq!(run(dir.path(), &["check", "."]).code, 1);
    let sink = "    return client.responses.create(";
    let above = SHELL_SOURCE.replace(sink, &format!("    # noqa: AGL202\n{sink}\n"));
    let dir = TempDir::new().expect("temp dir");
    fs::write(dir.path().join("app.py"), above).expect("write app.py");
    assert_eq!(run(dir.path(), &["check", "."]).code, 1);
}
