//! End-to-end counter-examples from the overfitting audit: each heuristic below once silenced
//! a real finding because of a name, a folder or a library surface, not the code's semantics.

mod common;

use std::{fs, path::Path, process::Command};

/// Lines of `rule` when `source` is scanned as `rel` inside a fresh project.
fn lines_at(rel: &str, source: &str, rule: &str) -> Vec<u64> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    let path = dir.path().join(rel);
    fs::create_dir_all(path.parent().unwrap_or(Path::new("."))).expect("dirs");
    fs::write(&path, source).expect("source");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--preview", "--format", "json"])
        .arg(dir.path())
        .output()
        .expect("scan");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|f| f["rule_id"] == rule)
        .map(|f| f["start"]["line"].as_u64().expect("line"))
        .collect()
}

fn lines(source: &str, rule: &str) -> Vec<u64> {
    lines_at("app.py", source, rule)
}

const TOOL_HEAD: &str = "import os
import subprocess
import requests
from langchain_core.tools import tool


";

#[test]
fn a_masking_name_does_not_sanitize_a_shell_command() {
    let source = format!(
        "{TOOL_HEAD}def redact_pii(text):\n    return text.replace('@', '[at]')\n\n\n@tool\ndef run(cmd: str) -> str:\n    \"\"\"Run.\"\"\"\n    return os.system(redact_pii(cmd))\n"
    );
    assert!(!lines(&source, "ORG101").is_empty());
}

#[test]
fn a_short_slice_does_not_sanitize_a_shell_command() {
    let source = format!(
        "{TOOL_HEAD}@tool\ndef run(arg: str) -> str:\n    \"\"\"Run.\"\"\"\n    return os.system(arg[:8])\n"
    );
    assert!(!lines(&source, "ORG101").is_empty());
}

#[test]
fn a_short_slice_still_masks_a_logged_secret() {
    let source = "import os\nimport logging\nlogger = logging.getLogger(__name__)\nkey = os.environ['OPENAI_API_KEY']\nlogger.info('key %s', key[:4])\n";
    assert!(lines(source, "ORG203").is_empty());
}

const FETCH_HOST: &str = "import requests
from langchain_core.tools import tool


@tool
def fetch(host: str) -> str:
    \"\"\"Fetch.\"\"\"
    return requests.get(host + \"/status\").text
";

#[test]
fn a_host_named_parameter_is_not_operator_config() {
    assert!(!lines(FETCH_HOST, "ORG105").is_empty());
}

#[test]
fn a_tool_under_scripts_is_still_scanned_for_destinations() {
    assert!(!lines_at("scripts/fetch.py", FETCH_HOST, "ORG105").is_empty());
}

#[test]
fn a_prompt_method_on_any_object_does_not_gate_a_loop() {
    let source = "from pydantic_ai import Agent\n\nchatter = Agent(\"openai:gpt-5\")\n\n\ndef talk(reply: str, template) -> None:\n    while True:\n        text = template.prompt(reply)\n        reply = chatter.run_sync(text).output\n";
    assert!(!lines(source, "AGL502").is_empty());
}

#[test]
fn a_swallowed_jwt_error_before_a_command_is_fail_open() {
    let source = "import jwt\nimport subprocess\n\n\ndef handle(token, cmd, key):\n    try:\n        jwt.decode(token, key, algorithms=['HS256'])\n    except jwt.InvalidTokenError:\n        pass\n    subprocess.run(cmd, shell=True)\n";
    assert!(!lines(source, "AGL305").is_empty());
}

const CONFINED: &str = "import os
from langchain_core.tools import tool

ROOT = '/srv/data'


@tool
def read(name: str) -> str:
    \"\"\"Read.\"\"\"
    path = os.path.realpath(os.path.join(ROOT, name))
    if not path.startswith(PREFIX):
        raise ValueError(name)
    return open(path).read()
";

#[test]
fn startswith_without_a_trailing_separator_does_not_confine() {
    let source = CONFINED.replace("PREFIX", "ROOT");
    assert!(!lines(&source, "ORG104").is_empty());
}

#[test]
fn startswith_with_a_trailing_separator_confines() {
    let source = CONFINED.replace("PREFIX", "ROOT + os.sep");
    assert!(lines(&source, "ORG104").is_empty());
}

#[test]
fn realpath_of_a_joined_tool_argument_is_a_path_finding() {
    let source = "import os\nfrom langchain_core.tools import tool\n\nROOT = '/srv/data'\n\n\n@tool\ndef read(name: str) -> str:\n    \"\"\"Read.\"\"\"\n    return open(os.path.realpath(os.path.join(ROOT, name))).read()\n";
    assert!(!lines(source, "ORG104").is_empty());
}
