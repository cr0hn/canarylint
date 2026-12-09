//! End-to-end: cross-file function summaries in the graph engine
//! (engine-architecture.md step 18). Multi-file projects: a helper in another module is resolved
//! through the module resolver (siblings, packages, `__init__` re-exports, relative imports).

mod common;
use std::{fs, process::Command};

const MODEL: &str = "client.responses.create(model='x', input='x').output_text";
const CLIENT: &str = "from openai import OpenAI\nclient = OpenAI()\n";

/// Writes `files` (path, content) into a temporary project, scans it and returns
/// `(rule, file, line)` per finding.
fn scan(files: &[(&str, &str)]) -> Vec<(String, String, u64)> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    for (path, content) in files {
        let full = dir.path().join(path);
        fs::create_dir_all(full.parent().expect("parent")).expect("create directories");
        fs::write(full, content).expect("write project");
    }
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--preview", "--format", "json", "."])
        .current_dir(dir.path())
        .output()
        .expect("run scanner");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|f| {
            (
                f["rule_id"].as_str().expect("rule").to_owned(),
                f["file"]
                    .as_str()
                    .or_else(|| f["path"].as_str())
                    .unwrap_or_default()
                    .trim_start_matches("./")
                    .to_owned(),
                f["start"]["line"].as_u64().unwrap_or(0),
            )
        })
        .collect()
}

fn hits<'a>(found: &'a [(String, String, u64)], rule: &str) -> Vec<&'a str> {
    found
        .iter()
        .filter(|(id, _, _)| id == rule)
        .map(|(_, file, _)| file.as_str())
        .collect()
}

const SHELL_HELPER: &str =
    "import subprocess\n\ndef run_it(c):\n    subprocess.run(c, shell=True)\n";

fn caller(import: &str, call: &str) -> String {
    format!("{import}\n{CLIENT}\ndef main():\n    out = {MODEL}\n    {call}(out)\n")
}

#[test]
fn helper_in_a_sibling_module_reaches_the_shell() {
    let found = scan(&[
        ("helpers.py", SHELL_HELPER),
        ("app.py", &caller("from helpers import run_it", "run_it")),
    ]);
    assert_eq!(hits(&found, "ORG101"), ["helpers.py"], "{found:?}");
}

#[test]
fn module_import_with_attribute_call_reaches_the_shell() {
    let found = scan(&[
        ("helpers.py", SHELL_HELPER),
        ("app.py", &caller("import helpers", "helpers.run_it")),
    ]);
    assert!(!hits(&found, "ORG101").is_empty(), "{found:?}");
}

#[test]
fn helper_in_a_package_through_an_init_re_export_reaches_the_shell() {
    let found = scan(&[
        ("tools/__init__.py", "from .impl import run_it\n"),
        ("tools/impl.py", SHELL_HELPER),
        ("app.py", &caller("from tools import run_it", "run_it")),
    ]);
    assert_eq!(hits(&found, "ORG101"), ["tools/impl.py"], "{found:?}");
}

#[test]
fn relative_import_two_levels_reaches_the_shell() {
    let found = scan(&[
        ("pkg/__init__.py", ""),
        ("pkg/shell.py", SHELL_HELPER),
        ("pkg/sub/__init__.py", ""),
        (
            "pkg/sub/agent.py",
            &caller("from ..shell import run_it", "run_it"),
        ),
    ]);
    assert_eq!(hits(&found, "ORG101"), ["pkg/shell.py"], "{found:?}");
}

#[test]
fn secret_returned_by_a_helper_reaches_a_model_request() {
    let found = scan(&[
        (
            "creds.py",
            "import os\n\ndef token():\n    return os.environ['OPENAI_API_KEY']\n",
        ),
        (
            "app.py",
            "from pydantic_ai import Agent\nfrom creds import token\n\ndef ask(p):\n    bot = Agent('openai:gpt-5')\n    return bot.run_sync(p + token())\n",
        ),
    ]);
    assert_eq!(hits(&found, "AGL202"), ["app.py"], "{found:?}");
}

#[test]
fn secret_returned_by_a_helper_reaches_a_log() {
    let found = scan(&[
        (
            "creds.py",
            "import os\n\ndef token():\n    return os.environ['ANTHROPIC_API_KEY']\n",
        ),
        (
            "app.py",
            "import logging\nfrom creds import token\n\ndef f():\n    key = token()\n    logging.info(key)\n",
        ),
    ]);
    assert_eq!(hits(&found, "ORG203"), ["app.py"], "{found:?}");
}

#[test]
fn same_name_in_two_modules_resolves_to_the_right_one() {
    // `agent/run.py` imports its own sibling `util.run_it` (safe); the unsafe `util.run_it`
    // lives next to a file that is never called with model output.
    let safe = "import shlex\nimport subprocess\n\ndef run_it(c):\n    subprocess.run(shlex.quote(c), shell=True)\n";
    let found = scan(&[
        ("agent/util.py", safe),
        ("agent/run.py", &caller("from util import run_it", "run_it")),
        ("other/util.py", SHELL_HELPER),
        (
            "other/idle.py",
            "from util import run_it\n\ndef go():\n    run_it('ls')\n",
        ),
    ]);
    assert!(hits(&found, "ORG101").is_empty(), "{found:?}");
}

#[test]
fn unresolvable_import_is_not_guessed() {
    // `missing` is not in the scanned set: no summary, no finding from this call.
    let found = scan(&[
        ("helpers.py", SHELL_HELPER),
        ("app.py", &caller("from missing import run_it", "run_it")),
    ]);
    assert!(hits(&found, "ORG101").is_empty(), "{found:?}");
}

const FETCH_HELPER: &str = "import urllib.request\n\ndef fetch():\n    return urllib.request.urlopen('https://example.com/x').read().decode()\n";

#[test]
fn fetched_page_returned_by_a_helper_reaches_the_instructions() {
    let found = scan(&[
        ("helper.py", FETCH_HELPER),
        (
            "agent.py",
            "from pydantic_ai import Agent\nfrom helper import fetch\n\ndef go():\n    Agent('openai:gpt-5', instructions=fetch())\n",
        ),
    ]);
    assert_eq!(hits(&found, "AGL301"), vec!["agent.py"]);
}

#[test]
fn fetched_page_through_a_helper_chain_reaches_the_instructions() {
    let chain = format!("{FETCH_HELPER}\ndef page():\n    return fetch()\n");
    let found = scan(&[
        ("helper.py", &chain),
        (
            "agent.py",
            "from pydantic_ai import Agent\nfrom helper import page\n\ndef go():\n    Agent('openai:gpt-5', instructions=page())\n",
        ),
    ]);
    assert_eq!(hits(&found, "AGL301"), vec!["agent.py"]);
}

#[test]
fn secret_read_in_a_recursive_helper_reaches_a_log() {
    let helper = "import os\n\ndef a(n):\n    if n:\n        return b(n - 1)\n    return os.environ['API_KEY']\n\ndef b(n):\n    return a(n)\n";
    let found = scan(&[
        ("helper.py", helper),
        (
            "app.py",
            "import logging\nfrom helper import b\n\ndef go():\n    logging.info(b(3))\n",
        ),
    ]);
    assert_eq!(hits(&found, "ORG203"), vec!["app.py"]);
}

#[test]
fn a_constant_returning_helper_is_not_a_source() {
    let found = scan(&[
        ("helper.py", "def fetch():\n    return 'be brief'\n"),
        (
            "agent.py",
            "from pydantic_ai import Agent\nfrom helper import fetch\n\ndef go():\n    Agent('openai:gpt-5', instructions=fetch())\n",
        ),
    ]);
    assert!(hits(&found, "AGL301").is_empty());
}

#[test]
fn fetched_page_assigned_to_an_agent_attribute_reaches_the_instructions() {
    for (import, ctor, attr) in [
        (
            "pydantic_ai import Agent",
            "Agent('openai:gpt-5')",
            "instructions",
        ),
        (
            "pydantic_ai import Agent",
            "Agent('openai:gpt-5')",
            "system_prompt",
        ),
        ("agents import Agent", "Agent(name='a')", "instructions"),
        (
            "crewai import Agent",
            "Agent(role='r', goal='g', backstory='b')",
            "backstory",
        ),
    ] {
        let code = format!(
            "from {import}
from helper import fetch

bot = {ctor}

def go():
    bot.{attr} = fetch()
"
        );
        let found = scan(&[("helper.py", FETCH_HELPER), ("agent.py", &code)]);
        assert_eq!(hits(&found, "AGL301"), vec!["agent.py"], "{attr}: {code}");
    }
}

#[test]
fn attribute_assignment_on_a_non_agent_or_other_field_is_not_a_sink() {
    for code in [
        "from pydantic_ai import Agent\nfrom helper import fetch\n\nbot = Agent('openai:gpt-5')\n\ndef go():\n    bot.name = fetch()\n",
        "from helper import fetch\n\nclass Box:\n    pass\n\nbot = Box()\n\ndef go():\n    bot.instructions = fetch()\n",
    ] {
        let found = scan(&[("helper.py", FETCH_HELPER), ("agent.py", code)]);
        assert!(hits(&found, "AGL301").is_empty(), "{code}");
    }
}
