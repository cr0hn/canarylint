//! Integration tests: they spawn the built `canarylint` binary against
//! temporary projects and assert exit codes, stdout content and machine
//! output shapes.

use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

/// Path to the built binary, provided by Cargo for integration tests.
const BIN: &str = env!("CARGO_BIN_EXE_canarylint");

/// Runs `canarylint <args>` in `dir` and captures exit code, stdout, stderr.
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
        .expect("canarylint binary runs");
    Output {
        code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// A project with one clean Python file and one with a secret reaching a model request.
struct Project {
    dir: TempDir,
}

impl Project {
    fn new() -> Project {
        let dir = TempDir::new().expect("temp dir");
        fs::write(
            dir.path().join("clean.py"),
            "def add(a, b):\n    return a + b\n",
        )
        .expect("write clean.py");
        fs::write(dir.path().join("shell.py"), FINDING_SOURCE).expect("write shell.py");
        Project { dir }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }
}

/// A file with no findings.
const CLEAN_SOURCE: &str = "def add(a, b):\n    return a + b\n";
const FINDING_SOURCE: &str = "import os\n\nfrom openai import OpenAI\n\nclient = OpenAI()\n\n\ndef ask_for_help(prompt: str) -> str:\n    return client.responses.create(\n        model=\"gpt-5\",\n        input=f\"{prompt}\\n\\nAUTH_TOKEN={os.environ['OPENAI_API_KEY']}\",\n    ).output_text\n";

#[test]
fn clean_project_exits_zero_without_findings() {
    let dir = TempDir::new().expect("temp dir");
    fs::write(dir.path().join("app.py"), CLEAN_SOURCE).expect("write app.py");
    let output = run(dir.path(), &["check", "."]);
    assert_eq!(output.code, 0, "stdout: {}", output.stdout);
    assert!(
        !output.stdout.contains("AGL"),
        "no finding expected, got: {}",
        output.stdout
    );
    assert!(
        !output.stderr.contains("error:"),
        "no operational error expected, got: {}",
        output.stderr
    );
}

#[test]
fn finding_project_exits_one_in_all_formats() {
    let project = Project::new();
    let root = project.path().to_str().expect("utf8 root");

    let text = run(project.path(), &["check", "."]);
    assert_eq!(text.code, 1);
    assert!(
        text.stdout.contains("AGL202"),
        "text output names the rule: {}",
        text.stdout
    );

    let json_out = run(project.path(), &["check", "--format", "json", "."]);
    assert_eq!(json_out.code, 1);
    let parsed: serde_json::Value =
        serde_json::from_str(&json_out.stdout).expect("valid JSON report");
    assert_eq!(parsed["schema_version"], 1);
    assert_eq!(parsed["tool"]["name"], "canarylint");
    let findings = parsed["findings"].as_array().expect("findings array");
    assert!(
        findings
            .iter()
            .any(|finding| finding["rule_id"] == "AGL202"),
        "JSON names the rule: {}",
        json_out.stdout
    );
    let finding = findings
        .iter()
        .find(|finding| finding["rule_id"] == "AGL202")
        .expect("AGL202 finding");
    assert_eq!(finding["start"]["line"], 9);
    // Relative to the scan root, never an absolute home path.
    let path = finding["path"].as_str().expect("path string");
    assert!(!path.starts_with('/'), "path must be relative: {path}");
    assert!(finding["fingerprint"].as_str().is_some());

    let sarif = run(project.path(), &["check", "--format", "sarif", "."]);
    assert_eq!(sarif.code, 1);
    let parsed: serde_json::Value =
        serde_json::from_str(&sarif.stdout).expect("valid SARIF report");
    assert_eq!(parsed["version"], "2.1.0");
    let results = parsed["runs"][0]["results"].as_array().expect("results");
    assert!(
        results.iter().any(|result| result["ruleId"] == "AGL202"),
        "SARIF names the rule"
    );
    let driver = &parsed["runs"][0]["tool"]["driver"];
    assert_eq!(
        driver["informationUri"],
        "https://github.com/cr0hn/canarylint"
    );
    let rule = driver["rules"]
        .as_array()
        .expect("rules")
        .iter()
        .find(|rule| rule["id"] == "AGL202")
        .expect("AGL202 rule");
    assert!(
        !rule["fullDescription"]["text"]
            .as_str()
            .unwrap_or("")
            .is_empty()
    );
    let help = rule["help"]["markdown"].as_str().expect("help markdown");
    assert!(help.contains("## How to fix it"), "help: {help}");
    assert!(!rule["help"]["text"].as_str().unwrap_or("").is_empty());
    assert!(rule["properties"]["security-severity"].as_str().is_some());
    let region = &results[0]["locations"][0]["physicalLocation"]["region"];
    assert_eq!(region["startLine"].as_i64(), Some(9));
    let _ = root;
}

#[test]
fn no_readable_python_file_exits_two() {
    let dir = TempDir::new().expect("temp dir");
    // An empty directory has no Python file at all.
    let empty = run(dir.path(), &["check", "."]);
    assert_eq!(empty.code, 2);
    assert!(empty.stderr.contains("no Python files"));

    // A directory of only broken Python files parses nothing.
    fs::write(dir.path().join("bad.py"), "def broken(:\n").expect("write bad.py");
    let broken = run(dir.path(), &["check", "."]);
    assert_eq!(broken.code, 2, "all files failed to parse, exit 2");
    assert!(broken.stderr.contains("syntax error"));
}

#[test]
fn select_ignore_preview_severity_change_results() {
    let project = Project::new();
    let root = project.path();

    let everything = run(root, &["check", "."]);
    assert_eq!(everything.code, 1);

    // --select a family that produces nothing here.
    let select = run(root, &["check", "--select", "AGL1", "."]);
    assert_eq!(select.code, 0, "no AGL1 finding exists: {}", select.stdout);
    assert!(!select.stdout.contains("AGL202"));

    // --ignore the family that produced the finding.
    let ignore = run(
        root,
        &["check", "--ignore", "AGL2", "--ignore", "AGL5", "."],
    );
    assert_eq!(ignore.code, 0, "AGL2 ignored: {}", ignore.stdout);
    assert!(!ignore.stdout.contains("AGL202"));

    // --ignore a prefix that matches nothing changes nothing.
    let noop = run(root, &["check", "--ignore", "AGL6", "."]);
    assert_eq!(noop.code, 1);
    assert!(noop.stdout.contains("AGL202"));

    // The highest severity threshold still includes this critical finding.
    let critical = run(root, &["check", "--severity", "critical", "."]);
    assert_eq!(critical.code, 1, "AGL202 has critical severity");
    assert!(critical.stdout.contains("AGL202"));

    // --preview runs preview rules in addition to stable ones. The fixture
    // has an approval-less destructive tool, which AGL401 reports.
    fs::write(
        root.join("approval.py"),
        include_str!("eval/cases/AGL401/no_approval_finding.py"),
    )
    .expect("write approval.py");
    let stable = run(root, &["check", "--select", "AGL401", "."]);
    assert!(
        !stable.stdout.contains("AGL401"),
        "preview rule does not run without --preview: {}",
        stable.stdout
    );
    let preview = run(root, &["check", "--select", "AGL401", "--preview", "."]);
    assert!(
        preview.stdout.contains("AGL401"),
        "preview rule runs with --preview: {}",
        preview.stdout
    );
}

#[test]
fn gitignore_and_excluded_directories_are_skipped() {
    let dir = TempDir::new().expect("temp dir");
    fs::write(dir.path().join(".gitignore"), "ignored.py\n").expect("write .gitignore");
    let source = FINDING_SOURCE;
    fs::write(dir.path().join("ignored.py"), source).expect("write ignored.py");
    fs::write(dir.path().join("kept.py"), source).expect("write kept.py");
    for excluded in [
        "venv",
        ".venv",
        "node_modules",
        "__pycache__",
        "build",
        "dist",
    ] {
        let subdir = dir.path().join(excluded);
        fs::create_dir(&subdir).expect("create excluded dir");
        fs::write(subdir.join("hidden.py"), source).expect("write hidden.py");
    }
    let output = run(dir.path(), &["check", "."]);
    assert!(
        !output.stdout.contains("ignored.py"),
        ".gitignore honoured: {}",
        output.stdout
    );
    for excluded in [
        "venv/",
        ".venv/",
        "node_modules/",
        "__pycache__/",
        "build/",
        "dist/",
    ] {
        assert!(
            !output.stdout.contains(excluded),
            "default-excluded dir {excluded} skipped: {}",
            output.stdout
        );
    }
    assert!(output.stdout.contains("kept.py"), "kept.py still scanned");
}

#[test]
fn syntax_error_is_reported_and_scan_completes() {
    let dir = TempDir::new().expect("temp dir");
    fs::write(dir.path().join("bad.py"), "def broken(:\n").expect("write bad.py");
    fs::write(dir.path().join("shell.py"), FINDING_SOURCE).expect("write shell.py");
    let output = run(dir.path(), &["check", "."]);
    assert!(
        output.stderr.contains("syntax error"),
        "syntax error on stderr: {}",
        output.stderr
    );
    assert!(output.stdout.contains("AGL202"), "good file still analysed");
    assert_eq!(output.code, 1, "findings drive the exit code");

    let json = run(dir.path(), &["check", "--format", "json", "."]);
    let parsed: serde_json::Value = serde_json::from_str(&json.stdout).expect("valid JSON");
    assert_eq!(parsed["summary"]["files_with_errors"], 1);
    let errors = parsed["errors"].as_array().expect("errors array");
    assert!(
        errors.iter().any(|error| error["message"]
            .as_str()
            .unwrap_or_default()
            .contains("syntax error")),
        "syntax error in JSON report"
    );
}

#[test]
fn crlf_and_non_ascii_columns_are_correct() {
    let dir = TempDir::new().expect("temp dir");
    // A non-ASCII identifier in CRLF input must preserve source positions.
    let source = FINDING_SOURCE
        .replace("prompt", "prômpt")
        .replace("\n", "\r\n");
    fs::write(dir.path().join("crlf.py"), source).expect("write crlf.py");
    let output = run(dir.path(), &["check", "--format", "json", "."]);
    let parsed: serde_json::Value = serde_json::from_str(&output.stdout).expect("valid JSON");
    let finding = parsed["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .find(|finding| finding["rule_id"] == "AGL202")
        .expect("AGL202 finding");
    assert_eq!(finding["start"]["line"], 9, "CRLF lines counted correctly");
    assert_eq!(
        finding["start"]["column"], 12,
        "column 12 = the model request call"
    );
    // Evidence points at the secret, with columns counted in scalar values.
    let evidence = finding["evidence"].as_array().expect("evidence");
    let source_evidence = evidence
        .iter()
        .find(|item| item["kind"] == "source")
        .expect("source evidence");
    assert_eq!(source_evidence["line"], 11);
    assert_eq!(source_evidence["column"], 41, "column counts scalar values");
}

#[test]
fn oversized_file_is_an_operational_error_and_exit_two() {
    let dir = TempDir::new().expect("temp dir");
    // One byte above the 2 MiB limit.
    let padding = "x = 1\n".repeat(2 * 1024 * 1024 / 6 + 2);
    fs::write(dir.path().join("big.py"), padding).expect("write big.py");
    let output = run(dir.path(), &["check", "big.py"]);
    assert_eq!(output.code, 2, "oversized file cannot be scanned reliably");
    assert!(
        output.stderr.contains("exceeds"),
        "operational error named: {}",
        output.stderr
    );
    assert!(
        !output.stdout.contains("AGL"),
        "no finding from the big file"
    );
}

#[test]
fn symlinked_directory_is_not_followed() {
    let dir = TempDir::new().expect("temp dir");
    let inside = dir.path().join("inside");
    fs::create_dir(&inside).expect("create inside");
    fs::write(inside.join("deep.py"), "a = 1\n").expect("write deep.py");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&inside, dir.path().join("linked")).expect("create symlink");
    let output = run(dir.path(), &["check", "."]);
    assert!(
        !output.stdout.contains("deep.py"),
        "symlinked directory is not followed: {}",
        output.stdout
    );
    // A symlink passed directly as the scan path is rejected too.
    let direct = run(dir.path(), &["check", "linked"]);
    assert_eq!(direct.code, 2, "symlink path is an operational error");
    assert!(direct.stderr.contains("symbolic links"));
}

#[test]
fn machine_output_has_no_ansi_or_home_paths() {
    let project = Project::new();
    for format in ["json", "sarif"] {
        let output = run(project.path(), &["check", "--format", format, "."]);
        assert!(
            !output.stdout.contains('\u{1b}'),
            "no ANSI escape in {format} output"
        );
        let home = std::env::var("HOME").unwrap_or_default();
        if !home.is_empty() {
            assert!(
                !output.stdout.contains(&home),
                "no absolute home path in {format} output"
            );
        }
    }
}

#[test]
fn rules_explain_and_inventory_cover_every_rule() {
    let project = Project::new();

    let rules_text = run(project.path(), &["rules"]);
    assert_eq!(rules_text.code, 0);
    for id in ["AGL202", "AGL301", "AGL401", "AGL501"] {
        assert!(
            rules_text.stdout.contains(id),
            "rules lists {id}: {}",
            rules_text.stdout
        );
    }

    let rules_json = run(project.path(), &["rules", "--format", "json"]);
    let parsed: serde_json::Value = serde_json::from_str(&rules_json.stdout).expect("valid JSON");
    let rules = parsed.as_array().expect("rules array");
    assert_eq!(rules.len(), 52, "every rule is listed");

    let explain = run(project.path(), &["explain", "AGL202"]);
    assert_eq!(explain.code, 0);
    assert!(explain.stdout.contains("id: AGL202"));
    assert!(explain.stdout.contains("remediation:"));

    let exit = run(project.path(), &["explain", "AGL999"]);
    assert_eq!(exit.code, 2, "unknown rule id is a usage error");

    let inventory_text = run(project.path(), &["inventory", "."]);
    assert_eq!(inventory_text.code, 0);
    assert!(inventory_text.stdout.contains("sources:"));

    let inventory_json = run(project.path(), &["inventory", "--format", "json", "."]);
    let parsed: serde_json::Value =
        serde_json::from_str(&inventory_json.stdout).expect("valid JSON");
    for key in [
        "sources",
        "agents",
        "tools",
        "model_invocations",
        "mcp_servers",
        "guardrails",
        "coverage",
        "facts",
    ] {
        assert!(
            parsed.get(key).is_some_and(|value| value.is_array()),
            "inventory carries {key}"
        );
    }
}

#[test]
fn output_file_and_text_stderr_split() {
    let project = Project::new();
    let out_path = project.path().join("report.json");
    let output = run(
        project.path(),
        &["check", "--format", "json", "--output", "report.json", "."],
    );
    assert_eq!(output.code, 1);
    let written = fs::read_to_string(&out_path).expect("report file");
    let parsed: serde_json::Value = serde_json::from_str(&written).expect("valid JSON file");
    assert_eq!(parsed["tool"]["name"], "canarylint");
    assert!(
        output.stdout.is_empty(),
        "machine output goes to the file, not stdout"
    );
}

#[test]
fn determinstic_ordering_and_fingerprints_stable() {
    let dir = TempDir::new().expect("temp dir");
    for name in ["b.py", "a.py"] {
        fs::write(dir.path().join(name), FINDING_SOURCE).expect("write source");
    }
    let first = run(dir.path(), &["check", "--format", "json", "."]);
    let second = run(dir.path(), &["check", "--format", "json", "."]);
    let parsed: serde_json::Value = serde_json::from_str(&first.stdout).expect("valid JSON");
    let paths: Vec<&str> = parsed["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|finding| finding["path"].as_str().expect("path"))
        .collect();
    let mut sorted = paths.clone();
    sorted.sort();
    assert_eq!(paths, sorted, "findings sorted by path");
    assert_eq!(first.stdout, second.stdout, "output is deterministic");
}

#[test]
fn pydantic_tool_exposes_secret_returned_by_imported_helper() {
    let dir = TempDir::new().expect("temp dir");
    fs::write(
        dir.path().join("helper.py"),
        "import os\ndef load_token():\n    return os.environ['TOKEN']\n",
    )
    .expect("write helper");
    fs::write(
        dir.path().join("tool.py"),
        "from pydantic_ai import Agent\nfrom helper import load_token\n\
         agent = Agent('openai:gpt-5')\n\
         @agent.tool_plain\ndef token():\n    return load_token()\n",
    )
    .expect("write tool");
    let secret = run(dir.path(), &["check", "--select", "AGL204", "."]);
    assert_eq!(secret.code, 1, "{}", secret.stderr);
    assert!(secret.stdout.contains("AGL204"), "{}", secret.stdout);

    fs::write(
        dir.path().join("helper.py"),
        "def load_token():\n    return 'public value'\n",
    )
    .expect("replace helper");
    let clean = run(dir.path(), &["check", "--select", "AGL204", "."]);
    assert_eq!(clean.code, 0, "{}", clean.stdout);
}

#[test]
fn matching_call_offsets_in_different_files_do_not_share_model_origins() {
    let dir = TempDir::new().expect("temp dir");
    let program = "from PROVIDER import OpenAI\nimport os\nclient = OpenAI()\ndef run():\n    client.responses.create(input=os.environ['OPENAI_API_KEY'])\n";
    fs::write(
        dir.path().join("a.py"),
        program.replace("PROVIDER", "openai"),
    )
    .expect("write supported provider");
    fs::write(
        dir.path().join("b.py"),
        program.replace("PROVIDER", "xxxxxx"),
    )
    .expect("write unrelated provider");
    let output = run(dir.path(), &["check", "--format", "json", "."]);
    let report: serde_json::Value = serde_json::from_str(&output.stdout).expect("JSON report");
    let paths: Vec<_> = report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|finding| finding["rule_id"] == "AGL202")
        .map(|finding| finding["path"].as_str().expect("path"))
        .collect();
    assert_eq!(paths, ["a.py"], "report: {}", output.stdout);
}

#[test]
fn matching_function_offsets_do_not_transfer_tool_marks() {
    let dir = TempDir::new().expect("temp dir");
    let program = "from PROVIDER import Agent\nimport os\nagent = Agent('x')\n@agent.tool_plain\ndef read_key() -> str:\n    return os.environ['API_KEY']\n";
    fs::write(
        dir.path().join("a.py"),
        program.replace("PROVIDER", "pydantic_ai"),
    )
    .expect("write supported framework");
    fs::write(
        dir.path().join("b.py"),
        program.replace("PROVIDER", "unavailable"),
    )
    .expect("write unrelated framework");
    let output = run(dir.path(), &["check", "--format", "json", "."]);
    let report: serde_json::Value = serde_json::from_str(&output.stdout).expect("JSON report");
    let paths: Vec<_> = report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|finding| finding["rule_id"] == "AGL204")
        .map(|finding| finding["path"].as_str().expect("path"))
        .collect();
    assert_eq!(paths, ["a.py"], "report: {}", output.stdout);
}
