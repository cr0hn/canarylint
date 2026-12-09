//! End-to-end evidence for two precision rules: a loop that blocks on a human each iteration
//! is not an unbounded model loop (AGL502), and publishable keys or non-secret environment
//! reads are not credentials (AGL201, ORG203).

mod common;

use std::{fs, process::Command};

fn rule_lines(source: &str, rule: &str) -> Vec<u64> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    fs::write(dir.path().join("app.py"), source).expect("app");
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

const LOOP_HEAD: &str = "from pydantic_ai import Agent

chatter = Agent(\"openai:gpt-5\")


def talk(reply: str) -> None:
";

#[test]
fn a_loop_that_blocks_on_input_is_human_gated() {
    let source = format!(
        "{LOOP_HEAD}    while True:\n        reply = chatter.run_sync(input('> ')).output\n"
    );
    assert!(rule_lines(&source, "AGL502").is_empty());
}

#[test]
fn a_loop_that_blocks_on_a_prompt_is_human_gated() {
    let source = format!(
        "import click\n{LOOP_HEAD}    while True:\n        text = click.prompt('> ')\n        reply = chatter.run_sync(text).output\n"
    );
    assert!(rule_lines(&source, "AGL502").is_empty());
}

#[test]
fn a_loop_without_a_human_in_it_is_still_unbounded() {
    let source =
        format!("{LOOP_HEAD}    while True:\n        reply = chatter.run_sync(reply).output\n");
    assert_eq!(rule_lines(&source, "AGL502").len(), 1);
}

#[test]
fn publishable_client_keys_are_not_hardcoded_credentials() {
    let source = "POSTHOG_API_KEY = \"phc_MTwMcqOjMpTdTdrYwQUlsWaKkB7C8MPAw9YyZhRv8B8\"\n\
                  STRIPE_API_KEY = \"pk_live_51Hx9d8f7a6b5c4d3e2f1a0b9c8d\"\n\
                  OPENAI_API_KEY = \"sk-9d8f7a6b5c4d3e2f1a0b9c8d\"\n";
    assert_eq!(rule_lines(source, "AGL201"), vec![3]);
}

const ENV_SOURCE: &str = "import logging
import os

logger = logging.getLogger(__name__)


def limit(env=None):
    source = os.environ if env is None else env
    raw = source.get(\"MAX_TREE_ELEMENTS\", \"\")
    logger.warning(\"bad %r\", raw)


def key(env=None):
    source = os.environ if env is None else env
    raw = source.get(\"OPENAI_API_KEY\", \"\")
    logger.warning(\"bad %r\", raw)
";

#[test]
fn a_non_secret_key_read_from_an_environment_alias_is_not_logged_as_a_secret() {
    assert_eq!(rule_lines(ENV_SOURCE, "ORG203"), vec![16]);
}

const MASKED_SOURCE: &str = "import logging
import os

logger = logging.getLogger(__name__)


def mask_key(value):
    return value


def merged():
    env = {**os.environ}
    logger.info(\"base=%s\", env.get(\"BASE_URL\"))
    logger.info(\"key=%s\", env.get(\"SERVICE_API_KEY\"))


def masked():
    key = os.environ[\"OPENAI_API_KEY\"]
    logger.info(\"prefix=%s\", key[:4])
    logger.info(\"suffix=%s\", key[-4:])
    logger.info(\"masked=%s\", mask_key(key))
    logger.info(\"rest=%s\", key[4:])
";

#[test]
fn masks_and_short_slices_sanitize_but_the_secret_itself_and_long_slices_do_not() {
    assert_eq!(rule_lines(MASKED_SOURCE, "ORG203"), vec![14, 22]);
}

const TWO_SECRETS_SOURCE: &str = "import logging
import os

logger = logging.getLogger(__name__)


def both():
    a = os.environ[\"A_API_KEY\"]
    b = os.environ[\"B_API_KEY\"]
    logger.info(\"%s %s\", a, b)
";

#[test]
fn one_logging_call_with_two_secrets_is_reported_once() {
    assert_eq!(rule_lines(TWO_SECRETS_SOURCE, "ORG203"), vec![10]);
}
