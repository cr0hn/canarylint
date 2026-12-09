//! End-to-end: ORG203 reports a secret reaching a log only as the value itself or a string that
//! embeds it (f-string, concatenation, `%`, `format`, `join`); a value merely derived from it (a
//! path, an exception, a length, a hash, a boolean, a parsed or decoded object) does not carry it.

mod common;

use std::{fs, process::Command};

fn agl203_lines(source: &str) -> Vec<u64> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    fs::write(dir.path().join("app.py"), source).expect("app");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--format", "json"])
        .arg(dir.path())
        .output()
        .expect("scan");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    let mut lines: Vec<u64> = report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|f| f["rule_id"] == "ORG203")
        .map(|f| f["start"]["line"].as_u64().expect("line"))
        .collect();
    lines.sort_unstable();
    lines
}

const HEAD: &str = "import base64
import json
import logging
import os
from pathlib import Path

logger = logging.getLogger(__name__)
key = os.environ[\"SERVICE_API_KEY\"]
";

/// Line of the `n`-th body line (1-based) after [`HEAD`].
fn line(n: u64) -> u64 {
    8 + n
}

#[test]
fn the_secret_and_strings_embedding_it_are_reported() {
    let body = "logger.info(key)
logger.info(f\"key={key}\")
logger.info(\"key=\" + key)
logger.info(\"key=%s\" % key)
logger.info(\"key={}\".format(key))
logger.info(\",\".join([key]))
logger.info(key.strip())
";
    assert_eq!(
        agl203_lines(&format!("{HEAD}{body}")),
        (1..=7).map(line).collect::<Vec<_>>()
    );
}

#[test]
fn a_path_built_from_the_secret_is_not_reported() {
    let body = "logger.info(\"cache %s\", os.path.join(\"/tmp\", key))
logger.info(\"cache %s\", Path(key))
logger.info(\"cache %s\", Path.home() / key)
";
    assert!(agl203_lines(&format!("{HEAD}{body}")).is_empty());
}

#[test]
fn an_exception_raised_while_using_the_secret_is_not_reported() {
    let body = "try:
    Path.home().joinpath(key).read_bytes()
except OSError as exc:
    logger.warning(\"read failed: %s\", exc)
try:
    base64.b64decode(key, validate=True)
except ValueError as exc:
    logger.warning(\"decode failed: %s\", exc)
";
    assert!(agl203_lines(&format!("{HEAD}{body}")).is_empty());
}

#[test]
fn a_length_hash_or_boolean_of_the_secret_is_not_reported() {
    let body = "logger.info(\"len %d\", len(key))
logger.info(\"hash %s\", hash(key))
logger.info(\"set %s\", bool(key))
logger.info(\"set %s\", key is not None)
logger.info(\"half %s\", len(key) // 2)
";
    assert!(agl203_lines(&format!("{HEAD}{body}")).is_empty());
}

#[test]
fn a_field_of_a_parsed_or_decoded_secret_is_not_reported() {
    let body = "data = json.loads(key)
logger.info(\"expires %s\", data[\"expires_at\"])
raw = base64.b64decode(key)
logger.info(\"payload %s\", raw.decode())
logger.info(\"keys %s\", list(data.keys()))
";
    assert!(agl203_lines(&format!("{HEAD}{body}")).is_empty());
}

#[test]
fn a_method_result_on_a_value_derived_from_the_secret_is_not_reported() {
    let body = "cache = Path.home() / key
logger.info(\"exists %s\", cache.exists())
logger.info(\"stat %s\", cache.stat())
";
    assert!(agl203_lines(&format!("{HEAD}{body}")).is_empty());
}

#[test]
fn a_helper_returning_a_path_built_from_the_secret_is_not_reported() {
    let body = "def cache_dir(name):
    return Path.home() / name

def cache_file(name):
    return os.path.join(\"/tmp\", name)

logger.info(\"cache %s\", cache_dir(key))
logger.info(\"cache %s\", cache_file(key))
";
    assert!(agl203_lines(&format!("{HEAD}{body}")).is_empty());
}

#[test]
fn a_helper_returning_a_string_embedding_the_secret_is_reported() {
    let body = "def header(token):
    return f\"Bearer {token}\"

def wrapped(token):
    return header(token)

logger.info(header(key))
logger.info(wrapped(key))
";
    assert_eq!(
        agl203_lines(&format!("{HEAD}{body}")),
        vec![line(7), line(8)]
    );
}

#[test]
fn a_helper_with_its_own_secret_source_follows_the_same_rule() {
    let body = "def derived():
    return Path.home() / os.environ[\"OTHER_API_KEY\"]

def direct():
    return os.environ[\"OTHER_API_KEY\"]

logger.info(derived())
logger.info(direct())
";
    assert_eq!(agl203_lines(&format!("{HEAD}{body}")), vec![line(8)]);
}
