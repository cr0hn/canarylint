//! Integration tests for `[tool.agentcanary]` configuration: per-file
//! ignores, validation errors, the no-configuration baseline and
//! precedence. Each test drives the built `agentcanary` binary against a
//! temporary project.
//!
//! Every scan happens at the project root, so report paths equal the
//! `per-file-ignores` pattern space: paths in the report are relative to
//! the scan root.

use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

/// Path to the built binary, provided by Cargo for integration tests.
const BIN: &str = env!("CARGO_BIN_EXE_agentcanary");

/// A file where model output reaches a model request: reports
/// `AGL202` (the corpus case shape of that rule).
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
    "        input=f\"{prompt}\\n\\nAUTH_TOKEN={os.environ['OPENAI_API_KEY']}\",\n",
    "    ).output_text\n",
);

/// A file with no findings.
const CLEAN_SOURCE: &str = "def add(a, b):\n    return a + b\n";

/// A scan's exit code and stdout.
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

/// Writes `dir/file` with `source`.
fn write_source(root: &Path, dir: &str, file: &str, source: &str) {
    fs::create_dir_all(root.join(dir)).expect("create subdir");
    fs::write(root.join(dir).join(file), source).expect("write source");
}

/// Writes one project: three directories, only `finding_dir/file` carries
/// the `AGL202` fixture, the rest are clean. A `pyproject.toml` carries
/// the given `[tool.agentcanary]` body.
fn project(config_body: &str, finding_dir: &str, _file: &str) -> TempDir {
    let dir = TempDir::new().expect("temp dir");
    let root = dir.path();
    write_source(
        root,
        "insecure",
        "shell.py",
        if finding_dir == "insecure" {
            SHELL_SOURCE
        } else {
            CLEAN_SOURCE
        },
    );
    write_source(
        root,
        "tests",
        "test_shell.py",
        if finding_dir == "tests" {
            SHELL_SOURCE
        } else {
            CLEAN_SOURCE
        },
    );
    write_source(
        root,
        "examples",
        "demo.py",
        if finding_dir == "examples" {
            SHELL_SOURCE
        } else {
            CLEAN_SOURCE
        },
    );
    let mut config = String::from("[tool.agentcanary]\n");
    config.push_str(config_body);
    fs::write(root.join("pyproject.toml"), config).expect("write pyproject");
    dir
}

/// Same without a `pyproject.toml`.
fn project_without_config(finding_dir: &str, _file: &str) -> TempDir {
    let dir = TempDir::new().expect("temp dir");
    let root = dir.path();
    write_source(
        root,
        "insecure",
        "shell.py",
        if finding_dir == "insecure" {
            SHELL_SOURCE
        } else {
            CLEAN_SOURCE
        },
    );
    write_source(
        root,
        "tests",
        "test_shell.py",
        if finding_dir == "tests" {
            SHELL_SOURCE
        } else {
            CLEAN_SOURCE
        },
    );
    write_source(
        root,
        "examples",
        "demo.py",
        if finding_dir == "examples" {
            SHELL_SOURCE
        } else {
            CLEAN_SOURCE
        },
    );
    dir
}

/// The `(rule_id, path)` pairs of a JSON report's findings.
fn finding_pairs(json_report: &str) -> Vec<(String, String)> {
    let parsed: serde_json::Value =
        serde_json::from_str(json_report).expect("check --format json prints a JSON report");
    parsed["findings"]
        .as_array()
        .expect("findings array")
        .iter()
        .map(|finding| {
            (
                finding["rule_id"].as_str().unwrap_or_default().to_owned(),
                finding["path"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

/// A full-project scan's JSON report, asserting the scan itself succeeded.
fn root_report(root: &Path) -> Vec<(String, String)> {
    let output = run(root, &["check", "--include-tests", "--format", "json", "."]);
    assert!(
        output.code == 0 || output.code == 1,
        "scan failed ({}): {}",
        output.code,
        output.stderr
    );
    finding_pairs(&output.stdout)
}

/// Same, with extra global flags.
fn root_report_with(root: &Path, extra: &[&str]) -> Vec<(String, String)> {
    let mut args: Vec<&str> = vec!["check", "--include-tests", "--format", "json"];
    args.extend_from_slice(extra);
    args.push(".");
    let output = run(root, &args);
    assert!(
        output.code == 0 || output.code == 1,
        "scan failed ({}): {}",
        output.code,
        output.stderr
    );
    finding_pairs(&output.stdout)
}

#[test]
fn single_file_fixture_reports_agl101() {
    // Precondition for every ignore test: the fixture reports when its
    // directory is scanned.
    let dir = project_without_config("tests", "test_shell.py");
    let report = root_report(dir.path());
    assert!(
        report.contains(&("AGL202".to_owned(), "tests/test_shell.py".to_owned())),
        "the fixture reports AGL202 for tests/test_shell.py: {report:?}"
    );
}

#[test]
fn per_file_dir_ignore_removes_findings_only_in_that_tree() {
    // `tests/` is ignored; the finding lives in tests/ so it disappears.
    let dir = project(
        "per-file-ignores = { \"tests/\" = [\"AGL202\"] }\n",
        "tests",
        "test_shell.py",
    );
    let report = root_report(dir.path());
    assert!(
        !report
            .iter()
            .any(|(rule, path)| rule == "AGL202" && path == "tests/test_shell.py"),
        "tests/ is ignored: {report:?}"
    );

    // The same pattern leaves a finding in another subtree untouched.
    let dir = project(
        "per-file-ignores = { \"tests/\" = [\"AGL202\"] }\n",
        "insecure",
        "shell.py",
    );
    let report = root_report(dir.path());
    assert!(
        report.contains(&("AGL202".to_owned(), "insecure/shell.py".to_owned())),
        "a finding outside tests/ is not ignored: {report:?}"
    );
}

#[test]
fn per_file_dir_without_trailing_slash_behaves_the_same() {
    let dir = project(
        "per-file-ignores = { \"tests\" = [\"AGL202\"] }\n",
        "tests",
        "test_shell.py",
    );
    let report = root_report(dir.path());
    assert!(
        !report
            .iter()
            .any(|(rule, path)| rule == "AGL202" && path == "tests/test_shell.py"),
        "a plain directory key matches every file under it: {report:?}"
    );
}

#[test]
fn per_file_file_ignore_removes_only_that_file() {
    let dir = project(
        "per-file-ignores = { \"examples/demo.py\" = [\"AGL202\"] }\n",
        "examples",
        "demo.py",
    );
    let report = root_report(dir.path());
    assert!(
        !report
            .iter()
            .any(|(rule, path)| rule == "AGL202" && path == "examples/demo.py"),
        "the named file is ignored: {report:?}"
    );

    // A different file under the same root is untouched.
    let dir = project(
        "per-file-ignores = { \"examples/demo.py\" = [\"AGL202\"] }\n",
        "insecure",
        "shell.py",
    );
    let report = root_report(dir.path());
    assert!(
        report.contains(&("AGL202".to_owned(), "insecure/shell.py".to_owned())),
        "another file is not ignored: {report:?}"
    );
}

#[test]
fn per_file_glob_ignore_matches_several_files() {
    let dir = project(
        "per-file-ignores = { \"**/test_*.py\" = [\"AGL202\"] }\n",
        "tests",
        "test_shell.py",
    );
    let report = root_report(dir.path());
    assert!(
        !report
            .iter()
            .any(|(rule, path)| rule == "AGL202" && path == "tests/test_shell.py"),
        "the glob matches tests/test_shell.py: {report:?}"
    );

    // The same glob does not govern the other subtrees.
    let dir = project(
        "per-file-ignores = { \"**/test_*.py\" = [\"AGL202\"] }\n",
        "insecure",
        "shell.py",
    );
    let report = root_report(dir.path());
    assert!(
        report.contains(&("AGL202".to_owned(), "insecure/shell.py".to_owned())),
        "the glob does not match insecure/shell.py: {report:?}"
    );
}

#[test]
fn unknown_rule_in_per_file_ignores_exits_two() {
    let dir = project(
        "per-file-ignores = { \"tests/\" = [\"AGL999\"] }\n",
        "tests",
        "test_shell.py",
    );
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 2, "stdout: {}", output.stdout);
    let message = format!("{}{}", output.stdout, output.stderr);
    assert!(message.contains("per-file-ignores"), "message: {message}");
    assert!(message.contains("AGL999"), "message: {message}");
    assert!(message.contains("pyproject.toml"), "message: {message}");
}

#[test]
fn unknown_field_exits_two() {
    let dir = project(
        "severity-lower-bound = \"high\"\n",
        "tests",
        "test_shell.py",
    );
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 2, "stdout: {}", output.stdout);
    let message = format!("{}{}", output.stdout, output.stderr);
    assert!(
        message.contains("unknown `tool.agentcanary.severity-lower-bound`"),
        "message: {message}"
    );
}

#[test]
fn empty_select_exits_two() {
    let dir = project("select = []\n", "tests", "test_shell.py");
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 2, "stdout: {}", output.stdout);
    assert!(
        format!("{}{}", output.stdout, output.stderr).contains("select"),
        "the message names the key: {}{}",
        output.stdout,
        output.stderr
    );
}

#[test]
fn empty_per_file_ignores_list_exits_two() {
    let dir = project(
        "per-file-ignores = { \"tests/\" = [] }\n",
        "tests",
        "test_shell.py",
    );
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 2, "stdout: {}", output.stdout);
    assert!(
        format!("{}{}", output.stdout, output.stderr).contains("at least one rule"),
        "the message names the reason: {}{}",
        output.stdout,
        output.stderr
    );
}

#[test]
fn no_configuration_matches_plain_scan() {
    // A `pyproject.toml` holding only an empty `per-file-ignores` table
    // must find exactly what the unconfigured scan finds.
    let plain = project_without_config("tests", "test_shell.py");
    let baseline = run(plain.path(), &["check", "--format", "json", "."]);

    let configured = project("per-file-ignores = { }\n", "tests", "test_shell.py");
    let with_config = run(configured.path(), &["check", "--format", "json", "."]);
    assert_eq!(baseline.code, with_config.code, "same exit code");
    assert_eq!(baseline.stderr, with_config.stderr, "same stderr");
    assert_eq!(
        baseline.stdout, with_config.stdout,
        "an empty configuration changes nothing"
    );
}

#[test]
fn explicit_command_line_select_overrides_per_file_ignore() {
    let dir = project(
        "per-file-ignores = { \"tests/\" = [\"AGL202\"] }\n",
        "tests",
        "test_shell.py",
    );
    let root = dir.path();
    let without_flags = root_report(root);
    assert!(
        !without_flags
            .iter()
            .any(|(rule, path)| rule == "AGL202" && path == "tests/test_shell.py"),
        "precondition: the ignore applies without flags: {without_flags:?}"
    );
    let with_select = root_report_with(root, &["--select", "AGL202"]);
    assert!(
        with_select
            .iter()
            .any(|(rule, path)| rule == "AGL202" && path == "tests/test_shell.py"),
        "an explicit command-line --select overrides the per-file ignore: {with_select:?}"
    );
}

#[test]
fn config_file_select_applies_and_command_line_wins() {
    let dir = project("select = [\"AGL1\"]\n", "tests", "test_shell.py");
    let root = dir.path();
    // Configuration `select` applies: nothing matches the AGL1 rules.
    let from_config = root_report(root);
    assert!(
        from_config.is_empty(),
        "config select = [AGL1] keeps the AGL202 finding out: {from_config:?}"
    );
    // The command line wins: selecting AGL202 explicitly reports again.
    let overridden = root_report_with(root, &["--select", "AGL202"]);
    assert!(
        overridden
            .iter()
            .any(|(rule, path)| rule == "AGL202" && path == "tests/test_shell.py"),
        "command line --select overrides the config file: {overridden:?}"
    );
}

/// Writes a project with the same vulnerable file in `src/`, `tests/`,
/// `test/`, `test_x.py`, `x_test.py`, `conftest.py` and `test.py`.
fn project_with_test_files() -> TempDir {
    let dir = TempDir::new().expect("tempdir");
    for path in [
        "src/app.py",
        "tests/a.py",
        "test/b.py",
        "src/test_x.py",
        "src/x_test.py",
        "src/conftest.py",
        "src/cases/test.py",
    ] {
        let full = dir.path().join(path);
        fs::create_dir_all(full.parent().expect("parent")).expect("mkdir");
        fs::write(full, SHELL_SOURCE).expect("write");
    }
    dir
}

#[test]
fn test_files_are_skipped_in_directory_scans_by_default() {
    let dir = project_with_test_files();
    let out = run(dir.path(), &["check", ".", "--format", "json"]);
    assert!(out.stdout.contains("src/app.py"), "{}", out.stdout);
    for skipped in [
        "tests/a.py",
        "test/b.py",
        "test_x.py",
        "x_test.py",
        "conftest.py",
        "cases/test.py",
    ] {
        assert!(
            !out.stdout.contains(skipped),
            "{skipped} scanned: {}",
            out.stdout
        );
    }
}

#[test]
fn include_tests_flag_and_config_key_scan_test_files() {
    let dir = project_with_test_files();
    let out = run(
        dir.path(),
        &["check", ".", "--include-tests", "--format", "json"],
    );
    for scanned in [
        "tests/a.py",
        "test/b.py",
        "test_x.py",
        "x_test.py",
        "conftest.py",
        "cases/test.py",
    ] {
        assert!(
            out.stdout.contains(scanned),
            "{scanned} missing: {}",
            out.stdout
        );
    }
    fs::write(
        dir.path().join("agentcanary.toml"),
        "include-tests = true\n",
    )
    .expect("write");
    let out = run(dir.path(), &["check", ".", "--format", "json"]);
    assert!(out.stdout.contains("tests/a.py"), "{}", out.stdout);
}

#[test]
fn explicit_test_paths_are_always_scanned() {
    let dir = project_with_test_files();
    let file = run(dir.path(), &["check", "tests/a.py", "--format", "json"]);
    assert!(file.stdout.contains("a.py"), "{}", file.stdout);
    let root = run(dir.path(), &["check", "tests", "--format", "json"]);
    assert!(root.stdout.contains("a.py"), "{}", root.stdout);
    let conftest = run(
        dir.path(),
        &["check", "src/conftest.py", "--format", "json"],
    );
    assert!(
        conftest.stdout.contains("conftest.py"),
        "{}",
        conftest.stdout
    );
}
