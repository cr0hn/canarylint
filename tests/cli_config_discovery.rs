//! Configuration discovery: the closest `agentcanary.toml`, `.agentcanary.toml`
//! or `pyproject.toml` with `[tool.agentcanary]`, searched upward from the
//! first scan path. Each test drives the built binary on a temporary project.

use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const BIN: &str = env!("CARGO_BIN_EXE_agentcanary");

/// A secret reaches a model request: reports `AGL202`.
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

/// Runs `agentcanary check <args>` from `cwd`; returns (exit code, stdout).
fn check(cwd: &Path, args: &[&str]) -> (i32, String) {
    let output = Command::new(BIN)
        .arg("check")
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("agentcanary binary runs");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

/// A project root holding `pkg/app/shell.py` with an `AGL202` finding.
fn project() -> TempDir {
    let dir = TempDir::new().expect("temp dir");
    let app = dir.path().join("pkg/app");
    fs::create_dir_all(&app).expect("create dirs");
    fs::write(app.join("shell.py"), SHELL_SOURCE).expect("write source");
    dir
}

fn write(dir: &Path, name: &str, text: &str) {
    fs::write(dir.join(name), text).expect("write config");
}

#[test]
fn finds_config_upward_from_the_scan_path_not_the_cwd() {
    let dir = project();
    write(
        dir.path(),
        "agentcanary.toml",
        "ignore = [\"AGL202\", \"AGL506\"]\n",
    );
    let elsewhere = TempDir::new().expect("temp dir");
    let target = dir.path().join("pkg/app");
    let (code, _) = check(elsewhere.path(), &[target.to_str().expect("utf8")]);
    assert_eq!(code, 0, "config found above the scan path must apply");
    // Control: without the file the finding is reported.
    fs::remove_file(dir.path().join("agentcanary.toml")).expect("remove");
    let (code, _) = check(elsewhere.path(), &[target.to_str().expect("utf8")]);
    assert_eq!(code, 1);
}

#[test]
fn dedicated_file_beats_pyproject_in_the_same_directory() {
    let dir = project();
    write(
        dir.path(),
        "pyproject.toml",
        "[tool.agentcanary]\nignore = [\"AGL202\"]\n",
    );
    write(dir.path(), "agentcanary.toml", "severity = \"low\"\n");
    let (code, _) = check(dir.path(), &["pkg"]);
    assert_eq!(
        code, 1,
        "agentcanary.toml wins, so the pyproject ignore is not read"
    );
}

#[test]
fn pyproject_without_the_table_is_skipped() {
    let dir = project();
    write(
        dir.path(),
        ".agentcanary.toml",
        "ignore = [\"AGL202\", \"AGL506\"]\n",
    );
    write(
        &dir.path().join("pkg"),
        "pyproject.toml",
        "[project]\nname = \"x\"\n",
    );
    let (code, _) = check(dir.path(), &["pkg/app"]);
    assert_eq!(
        code, 0,
        "the table-less pyproject is skipped; the file above applies"
    );
}

#[test]
fn closest_config_wins_in_a_nested_project() {
    let dir = project();
    write(
        dir.path(),
        "agentcanary.toml",
        "ignore = [\"AGL202\", \"AGL506\"]\n",
    );
    write(
        &dir.path().join("pkg"),
        "pyproject.toml",
        "[tool.agentcanary]\nseverity = \"low\"\n",
    );
    let (code, _) = check(dir.path(), &["pkg/app"]);
    assert_eq!(code, 1, "the nested pyproject shadows the outer ignore");
}

#[test]
fn config_flag_overrides_discovery() {
    let dir = project();
    write(
        dir.path(),
        "agentcanary.toml",
        "ignore = [\"AGL202\", \"AGL506\"]\n",
    );
    write(
        dir.path(),
        "other.toml",
        "[tool.agentcanary]\nseverity = \"low\"\n",
    );
    let (code, _) = check(dir.path(), &["pkg", "--config", "other.toml"]);
    assert_eq!(code, 1);
}

#[test]
fn format_and_warn_unused_ignores_come_from_the_file() {
    let dir = project();
    write(dir.path(), "agentcanary.toml", "format = \"json\"\n");
    let (_, stdout) = check(dir.path(), &["pkg"]);
    assert!(
        stdout.trim_start().starts_with('{'),
        "json output expected: {stdout}"
    );
    // An explicit flag wins over the file.
    let (_, stdout) = check(dir.path(), &["pkg", "--format", "text"]);
    assert!(!stdout.trim_start().starts_with('{'));
    // An unused ignore comment is reported only when the file asks for it.
    fs::write(
        dir.path().join("pkg/app/clean.py"),
        "x = 1  # agentcanary: ignore[AGL202] -- stale\n",
    )
    .expect("write");
    write(
        dir.path(),
        "agentcanary.toml",
        "format = \"json\"\nwarn-unused-ignores = true\n",
    );
    let (_, stdout) = check(dir.path(), &["pkg/app/clean.py"]);
    assert!(
        stdout.contains("AGL900"),
        "unused ignore expected: {stdout}"
    );
}
