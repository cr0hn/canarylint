//! Ruff-style output formats, run modes and configuration keys, driven
//! through the built `agentcanary` binary against temporary projects.

use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const BIN: &str = env!("CARGO_BIN_EXE_agentcanary");

/// A file that reports `AGL202`.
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
        .expect("agentcanary runs");
    Output {
        code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn write(dir: &Path, file: &str, text: &str) {
    let path = dir.join(file);
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    fs::write(path, text).expect("write");
}

fn project() -> TempDir {
    let dir = TempDir::new().expect("temp dir");
    write(dir.path(), "agent.py", SHELL_SOURCE);
    dir
}

fn json(text: &str) -> serde_json::Value {
    serde_json::from_str(text).expect("valid JSON")
}

#[test]
fn concise_is_one_line_per_finding() {
    let dir = project();
    let out = run(dir.path(), &["check", "--output-format", "concise", "."]);
    assert_eq!(out.code, 1, "{}{}", out.stdout, out.stderr);
    let line = out.stdout.lines().next().expect("a finding line");
    assert!(line.starts_with("agent.py:"), "{line}");
    assert!(line.contains(": AGL202 "), "{line}");
    assert_eq!(out.stdout.lines().count(), 1, "{}", out.stdout);
}

#[test]
fn format_is_an_alias_and_text_means_full() {
    let dir = project();
    let full = run(dir.path(), &["check", "--output-format", "full", "."]);
    let alias = run(dir.path(), &["check", "--format", "text", "."]);
    assert_eq!(full.stdout, alias.stdout);
    assert!(full.stdout.contains("remediation:"));
}

#[test]
fn github_format_emits_workflow_commands() {
    let dir = project();
    let out = run(dir.path(), &["check", "--output-format", "github", "."]);
    assert_eq!(out.code, 1);
    let line = out.stdout.lines().next().expect("a command");
    assert!(
        line.starts_with("::error title=agentcanary (AGL202),file=agent.py,line="),
        "{line}"
    );
    assert!(line.contains(",col="), "{line}");
    assert!(line.contains("::agent.py:"), "{line}");
}

#[test]
fn gitlab_format_is_code_quality_json() {
    let dir = project();
    let out = run(dir.path(), &["check", "--output-format", "gitlab", "."]);
    let issues = json(&out.stdout);
    let issue = &issues[0];
    assert_eq!(issue["check_name"], "AGL202");
    assert_eq!(issue["location"]["path"], "agent.py");
    assert!(issue["location"]["positions"]["begin"]["line"].is_u64());
    assert!(issue["fingerprint"].is_string());
    let severity = issue["severity"].as_str().expect("severity");
    assert!(["info", "minor", "major", "critical", "blocker"].contains(&severity));
}

#[test]
fn sarif_and_json_formats_parse() {
    let dir = project();
    for format in ["sarif", "json"] {
        let out = run(dir.path(), &["check", "--output-format", format, "."]);
        assert!(json(&out.stdout).is_object(), "{format}");
    }
}

#[test]
fn statistics_counts_per_rule() {
    let dir = project();
    let out = run(dir.path(), &["check", "--statistics", "."]);
    assert_eq!(out.code, 1);
    assert!(out.stdout.contains("AGL202"), "{}", out.stdout);
    assert!(!out.stdout.contains("remediation:"));
    let machine = run(
        dir.path(),
        &["check", "--statistics", "--output-format", "json", "."],
    );
    let rows = json(&machine.stdout);
    assert_eq!(rows[0]["code"], "AGL202");
    assert!(rows[0]["count"].as_u64().expect("count") >= 1);
}

#[test]
fn exit_zero_hides_findings_but_not_errors() {
    let dir = project();
    assert_eq!(run(dir.path(), &["check", "--exit-zero", "."]).code, 0);
    let empty = TempDir::new().expect("temp dir");
    assert_eq!(run(empty.path(), &["check", "--exit-zero", "."]).code, 2);
}

#[test]
fn show_files_lists_scanned_files() {
    let dir = project();
    write(dir.path(), "venv/skip.py", "x = 1\n");
    let out = run(dir.path(), &["check", "--show-files", "."]);
    assert_eq!(out.code, 0);
    assert_eq!(out.stdout.trim(), "agent.py");
}

#[test]
fn show_settings_prints_effective_settings() {
    let dir = project();
    write(
        dir.path(),
        "agentcanary.toml",
        "severity = \"high\"\nselect = [\"AGL2\"]\n",
    );
    let out = run(dir.path(), &["check", "--show-settings", "."]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let settings = json(&out.stdout);
    assert_eq!(settings["severity"], "high");
    assert_eq!(settings["select"][0], "AGL2");
    let file = settings["config_file"].as_str().expect("file");
    assert!(file.ends_with("agentcanary.toml"));
}

#[test]
fn output_format_in_config_and_flag_wins() {
    let dir = project();
    write(
        dir.path(),
        "agentcanary.toml",
        "output-format = \"concise\"\n",
    );
    let out = run(dir.path(), &["check", "."]);
    assert_eq!(out.stdout.lines().count(), 1, "{}", out.stdout);
    let flag = run(dir.path(), &["check", "--output-format", "json", "."]);
    assert!(json(&flag.stdout).is_object());
}

#[test]
fn extend_select_adds_to_a_selection() {
    let dir = project();
    write(
        dir.path(),
        "agentcanary.toml",
        "select = [\"AGL4\"]\nextend-select = [\"AGL2\"]\n",
    );
    assert_eq!(run(dir.path(), &["check", "."]).code, 1);
    write(dir.path(), "agentcanary.toml", "select = [\"AGL4\"]\n");
    assert_eq!(run(dir.path(), &["check", "."]).code, 0);
    let cli = run(dir.path(), &["check", "--extend-select", "AGL2", "."]);
    assert_eq!(cli.code, 1, "{}{}", cli.stdout, cli.stderr);
}

fn files(dir: &Path, args: &[&str]) -> Vec<String> {
    run(dir, args).stdout.lines().map(str::to_owned).collect()
}

#[test]
fn exclude_replaces_defaults_and_extend_exclude_adds() {
    let dir = TempDir::new().expect("temp dir");
    let root = dir.path();
    write(root, "src/a.py", SHELL_SOURCE);
    write(root, "venv/b.py", SHELL_SOURCE);
    assert_eq!(files(root, &["check", "--show-files", "."]), ["src/a.py"]);
    assert_eq!(
        files(root, &["check", "--show-files", "--exclude", "src", "."]),
        ["venv/b.py"]
    );
    let extended = ["check", "--show-files", "--extend-exclude", "src", "."];
    assert_eq!(files(root, &extended), Vec::<String>::new());
    write(root, "agentcanary.toml", "extend-exclude = [\"src/\"]\n");
    assert!(files(root, &["check", "--show-files", "."]).is_empty());
}

#[test]
fn force_exclude_applies_to_explicit_files() {
    let dir = project();
    let root = dir.path();
    write(
        root,
        "agentcanary.toml",
        "extend-exclude = [\"agent.py\"]\n",
    );
    assert_eq!(run(root, &["check", "agent.py"]).code, 1);
    let forced = ["check", "--force-exclude", "--show-files", "agent.py"];
    assert!(files(root, &forced).is_empty());
    write(
        root,
        "agentcanary.toml",
        "force-exclude = true\nextend-exclude = [\"agent.py\"]\n",
    );
    assert!(files(root, &["check", "--show-files", "agent.py"]).is_empty());
}

#[test]
fn respect_gitignore_can_be_turned_off() {
    let dir = project();
    let root = dir.path();
    write(root, ".gitignore", "ignored.py\n");
    write(root, "ignored.py", "x = 1\n");
    assert!(!files(root, &["check", "--show-files", "."]).contains(&"ignored.py".to_owned()));
    let off = ["check", "--show-files", "--no-respect-gitignore", "."];
    assert!(files(root, &off).contains(&"ignored.py".to_owned()));
    write(root, "agentcanary.toml", "respect-gitignore = false\n");
    assert!(files(root, &["check", "--show-files", "."]).contains(&"ignored.py".to_owned()));
}

#[test]
fn extend_inherits_another_config_and_child_wins() {
    let dir = project();
    let root = dir.path();
    write(
        root,
        "base.toml",
        "severity = \"critical\"\nselect = [\"AGL4\"]\n",
    );
    write(
        root,
        "agentcanary.toml",
        "extend = \"base.toml\"\nselect = [\"AGL2\"]\n",
    );
    let settings = json(&run(root, &["check", "--show-settings", "."]).stdout);
    assert_eq!(settings["severity"], "critical");
    assert_eq!(settings["select"], serde_json::json!(["AGL2"]));
}

#[test]
fn extend_cycle_and_missing_target_are_errors() {
    let dir = project();
    let root = dir.path();
    write(root, "agentcanary.toml", "extend = \"other.toml\"\n");
    write(root, "other.toml", "extend = \"agentcanary.toml\"\n");
    let out = run(root, &["check", "."]);
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("cycle"), "{}", out.stderr);
    write(root, "agentcanary.toml", "extend = \"missing.toml\"\n");
    assert_eq!(run(root, &["check", "."]).code, 2);
}

#[test]
fn config_accepts_a_path_and_inline_overrides() {
    let dir = project();
    let root = dir.path();
    write(root, "custom.toml", "severity = \"low\"\n");
    let both = [
        "check",
        "--config",
        "custom.toml",
        "--config",
        "severity = \"high\"",
        "--show-settings",
        ".",
    ];
    assert_eq!(json(&run(root, &both).stdout)["severity"], "high");
    assert_eq!(
        run(root, &["check", "--config", "severity = ", "."]).code,
        2
    );
    assert_eq!(run(root, &["check", "--config", "bogus = 1", "."]).code, 2);
    let two = [
        "check",
        "--config",
        "custom.toml",
        "--config",
        "custom.toml",
        ".",
    ];
    assert_eq!(run(root, &two).code, 2);
}

#[test]
fn discovery_walks_up_from_the_scanned_file() {
    let dir = project();
    let root = dir.path();
    write(
        root,
        "pyproject.toml",
        "[tool.agentcanary]\nignore = [\"AGL202\"]\n",
    );
    write(root, "pkg/m.py", SHELL_SOURCE);
    assert_eq!(run(root, &["check", "pkg/m.py"]).code, 0);
}

#[test]
fn invalid_config_values_are_errors() {
    let dir = project();
    for text in [
        "output-format = \"xml\"\n",
        "exclude = \"src\"\n",
        "respect-gitignore = \"yes\"\n",
        "extend-select = [\"AGL9999\"]\n",
    ] {
        write(dir.path(), "agentcanary.toml", text);
        assert_eq!(run(dir.path(), &["check", "."]).code, 2, "{text}");
    }
}

#[test]
fn message_does_not_repeat_the_rule_code() {
    let dir = project();
    for format in ["concise", "full"] {
        let out = run(dir.path(), &["check", "--output-format", format, "."]);
        assert!(!out.stdout.contains("AGL202: "), "{format}: {}", out.stdout);
        assert!(
            !out.stdout.contains("AGL202 AGL202"),
            "{format}: {}",
            out.stdout
        );
    }
    let out = run(dir.path(), &["check", "--output-format", "json", "."]);
    let report = json(&out.stdout);
    let message = report["findings"][0]["message"].as_str().expect("message");
    assert!(!message.starts_with("AGL"), "{message}");
}

#[test]
fn paths_are_relative_to_the_working_directory() {
    let dir = TempDir::new().expect("temp dir");
    write(dir.path(), "sub/agent.py", SHELL_SOURCE);
    let concise = run(dir.path(), &["check", "--output-format", "concise", "sub"]);
    assert!(
        concise.stdout.starts_with("sub/agent.py:"),
        "{}",
        concise.stdout
    );
    let github = run(dir.path(), &["check", "--output-format", "github", "sub"]);
    assert!(
        github.stdout.contains("file=sub/agent.py,"),
        "{}",
        github.stdout
    );
    let gitlab = run(dir.path(), &["check", "--output-format", "gitlab", "sub"]);
    assert_eq!(json(&gitlab.stdout)[0]["location"]["path"], "sub/agent.py");
    // JSON keeps the scan-relative path so fingerprints and baselines stay stable.
    let report = run(dir.path(), &["check", "--output-format", "json", "sub"]);
    assert_eq!(json(&report.stdout)["findings"][0]["path"], "agent.py");
}

#[test]
fn bare_filename_runs_without_a_warning() {
    let dir = project();
    let out = run(dir.path(), &["check", "agent.py"]);
    assert_eq!(out.code, 1, "{}{}", out.stdout, out.stderr);
    assert!(
        !out.stderr.contains("type inference disabled"),
        "{}",
        out.stderr
    );
}

#[test]
fn exclude_reaches_the_agent_config_walk() {
    let dir = TempDir::new().expect("temp dir");
    write(dir.path(), "agent.py", "x = 1\n");
    let settings = "{\"permissions\": {\"defaultMode\": \"bypassPermissions\"}}\n";
    write(dir.path(), "vendored/.claude/settings.json", settings);
    let args = ["check", "--preview", "--output-format", "concise"];
    let before = run(dir.path(), &[&args[..], &["."]].concat());
    assert!(
        before.stdout.contains("AGL701"),
        "{}{}",
        before.stdout,
        before.stderr
    );
    for flag in ["--exclude", "--extend-exclude"] {
        let out = run(dir.path(), &[&args[..], &[flag, "vendored", "."]].concat());
        assert!(!out.stdout.contains("AGL701"), "{flag}: {}", out.stdout);
    }
}

#[test]
fn type_inference_is_off_by_default_and_set_by_config_and_flags() {
    let dir = project();
    let root = dir.path();
    let settings = |args: &[&str]| json(&run(root, args).stdout)["type_inference"].clone();
    assert_eq!(settings(&["check", "--show-settings", "."]), false);
    assert_eq!(
        settings(&["check", "--type-inference", "--show-settings", "."]),
        true
    );
    write(root, "agentcanary.toml", "type-inference = true\n");
    assert_eq!(settings(&["check", "--show-settings", "."]), true);
    assert_eq!(
        settings(&["check", "--no-type-inference", "--show-settings", "."]),
        false
    );
    write(root, "agentcanary.toml", "type-inference = \"yes\"\n");
    assert_eq!(run(root, &["check", "."]).code, 2);
}
