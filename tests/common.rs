//! Custom query rules that stand in for the removed flow rules.
//!
//! The engine pieces behind them (validators, HTTP-input origin, sinks, dispatch, summaries,
//! secret propagation) are still used by the built-in rules, so the tests that exercise them
//! install these rules in the scanned project and assert on `ORG1xx` ids, one per removed rule.

use std::fs;
use std::path::Path;

/// Origins the removed rules treated as untrusted.
const UNTRUSTED: &str = "f.origin == \"model-output\" or f.origin == \"tool-result\" \
or f.origin == \"external-content\" or f.origin == \"http-input\"";

/// One rule: an origin condition, a sink and an extra condition on the flow kind.
fn rule(id: &str, sink: &str, origins: &str, kinds: &str) -> String {
    format!(
        "  - id: {id}\n    name: {id}\n    severity: high\n    confidence: high\n    \
message: \"{{origin}} reaches {{sink}} at {{location}}\"\n    \
where: 'flows.any(f, ({origins}) and f.sink == \"{sink}\"{kinds})'\n"
    )
}

/// Copies a fixture file or directory into a fresh project with the rules installed; scan
/// `.path()` of the result.
#[allow(dead_code, reason = "only the fixture-based tests stage a copy")]
pub fn stage(fixture: &Path) -> tempfile::TempDir {
    fn copy(from: &Path, to: &Path) {
        if from.is_dir() {
            fs::create_dir_all(to).expect("create dir");
            for entry in fs::read_dir(from).expect("read fixture dir") {
                let entry = entry.expect("entry");
                copy(&entry.path(), &to.join(entry.file_name()));
            }
        } else {
            fs::copy(from, to).expect("copy fixture");
        }
    }
    let dir = tempfile::tempdir().expect("temporary project");
    if fixture.is_dir() {
        copy(fixture, dir.path());
    } else {
        copy(
            fixture,
            &dir.path().join(fixture.file_name().expect("file name")),
        );
    }
    install_rules(dir.path());
    dir
}

/// The rules file text; a test that also needs a `spec:` section appends it.
pub fn rules_yaml() -> String {
    // Operand flows: everything but a value that is only returned.
    let operand = " and f.kind != \"function-return\"";
    let composed = " and (f.kind == \"composed\" or f.kind == \"through-call\")";
    let mut yaml = String::from("rules:\n");
    for (id, sink, origins, kinds) in [
        ("ORG101", "shell", UNTRUSTED, operand),
        ("ORG102", "dynamic-code", UNTRUSTED, operand),
        ("ORG103", "sql", UNTRUSTED, composed),
        ("ORG104", "filesystem", UNTRUSTED, operand),
        ("ORG105", "network", UNTRUSTED, operand),
        ("ORG106", "deserialization", UNTRUSTED, operand),
        (
            "ORG108",
            "template",
            "f.origin == \"model-output\"",
            operand,
        ),
        ("ORG203", "log", "f.origin == \"secret\"", operand),
        ("ORG601", "persistence", "f.origin == \"secret\"", operand),
    ] {
        yaml.push_str(&rule(id, sink, origins, kinds));
    }
    yaml
}

/// Writes `agentcanary-rules.yaml` into the project root `dir`.
pub fn install_rules(dir: &Path) {
    fs::write(dir.join("agentcanary-rules.yaml"), rules_yaml()).expect("write custom rules");
}
