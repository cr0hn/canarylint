//! End-to-end evidence that AGL305 fires only for a security control whose
//! failure path lets the protected action proceed.

use std::{fs, process::Command};

fn agl305_lines(source: &str) -> Vec<u64> {
    agl305(source).into_iter().map(|(line, _)| line).collect()
}

/// Line and confidence of every AGL305 finding.
fn agl305(source: &str) -> Vec<(u64, String)> {
    let dir = tempfile::tempdir().expect("temporary project");
    fs::write(dir.path().join("app.py"), source).expect("app");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--format", "json", "--preview"])
        .arg(dir.path())
        .output()
        .expect("scan");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|f| f["rule_id"] == "AGL305")
        .map(|f| {
            (
                f["start"]["line"].as_u64().expect("line"),
                f["confidence"].as_str().expect("confidence").to_owned(),
            )
        })
        .collect()
}

const SCHEMA_DEBUG_LOG: &str = "from jsonschema import validate, ValidationError


def route(result, schema):
    try:
        validate(instance=result, schema=schema)
    except ValidationError as e:
        logger.debug(f'JSON data does not pass schema validation: {e.message}')
    return dispatch(result['category'])
";

const PROJECT_VALIDATOR: &str = "import subprocess


def allowed(value):
    return value in {'ls'}


def check(value):
    if not allowed(value):
        raise PermissionError(value)


class Gate:
    def go(self, user):
        try:
            check(user)
        except PermissionError:
            pass
        subprocess.run(user)
";

#[test]
fn library_schema_check_named_validate_is_not_reported() {
    assert!(agl305(SCHEMA_DEBUG_LOG).is_empty());
}

#[test]
fn control_confidence_follows_its_basis() {
    // A project function that denies by raising is a control by structure.
    assert_eq!(agl305(PROJECT_VALIDATOR), vec![(15, "high".to_owned())]);
    // Only the handler message says a check failed: kept, at low confidence.
    assert_eq!(agl305(OPEN), vec![(3, "low".to_owned())]);
}

const OPEN: &str = "class Gate:
    def go(self, user):
        try:
            validate(user)
        except ValueError:
            logger.error('Validation failed; allowing request.')
            return {}
        return act(user)
";

const ERROR_PAYLOAD: &str = "class Gate:
    def go(self, user):
        try:
            validate(user)
        except ValueError as exc:
            return error_response(str(exc))
        return act(user)
";

const RETRY_TIMEOUT: &str = "import subprocess


def run(cmd):
    try:
        subprocess.run(cmd, timeout=5)
    except subprocess.TimeoutExpired:
        pass
    return None
";

const NOTIFY_RETURN: &str = "class Gate:
    def go(self, name):
        try:
            validate_name(name)
        except ValueError as exc:
            self.notify(str(exc))
            return
        self.save(name)
";

#[test]
fn control_failure_that_returns_an_allow_value_is_reported() {
    assert_eq!(agl305_lines(OPEN), vec![3]);
}

#[test]
fn error_payload_handler_is_not_reported() {
    assert!(agl305_lines(ERROR_PAYLOAD).is_empty());
}

#[test]
fn swallowed_timeout_of_a_shell_call_is_not_reported() {
    assert!(agl305_lines(RETRY_TIMEOUT).is_empty());
}

#[test]
fn notify_and_return_handler_is_not_reported() {
    assert!(agl305_lines(NOTIFY_RETURN).is_empty());
}

const SWALLOWED_TRIPWIRE: &str = "import subprocess

from agents import Agent, InputGuardrailTripwireTriggered, Runner

admin = Agent(name=\"admin\")


async def run_job(prompt):
    try:
        await Runner.run(admin, prompt)
    except InputGuardrailTripwireTriggered:
        pass
    subprocess.run([\"bash\", \"-c\", \"rm -rf /tmp/staging/draft\"], check=True)
";

#[test]
fn swallowed_framework_tripwire_is_a_structural_control() {
    assert_eq!(agl305(SWALLOWED_TRIPWIRE), vec![(9, "high".to_owned())]);
}
