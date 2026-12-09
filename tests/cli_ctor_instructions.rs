//! End-to-end: constructor keywords of the OpenAI Agents and CrewAI agent classes are
//! `Instruction` sinks, the same as the attribute-assignment form.
use std::{fs, process::Command};

const HELPER: &str = "import os\nimport urllib.request\n\ndef fetch():\n    return urllib.request.urlopen('https://example.com/x').read().decode()\n\ndef token():\n    return os.environ['OPENAI_API_KEY']\n";

fn rules(files: &[(&str, &str)]) -> Vec<String> {
    let dir = tempfile::tempdir().expect("temporary project");
    for (path, content) in files {
        fs::write(dir.path().join(path), content).expect("write project");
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
        .map(|f| f["rule_id"].as_str().expect("rule").to_owned())
        .collect()
}

/// (import, constructor with `{v}` where the value goes)
const CTORS: [(&str, &str); 6] = [
    ("agents import Agent", "Agent(name='a', instructions={v})"),
    (
        "crewai import Agent",
        "Agent(role={v}, goal='g', backstory='b')",
    ),
    (
        "crewai import Agent",
        "Agent(role='r', goal={v}, backstory='b')",
    ),
    (
        "crewai import Agent",
        "Agent(role='r', goal='g', backstory={v})",
    ),
    (
        "crewai import Task",
        "Task(description={v}, expected_output='o')",
    ),
    (
        "crewai import Task",
        "Task(description='d', expected_output={v})",
    ),
];

fn scan_ctor(import: &str, ctor: &str, value: &str) -> (String, Vec<String>) {
    let ctor = ctor.replace("{v}", value);
    let code =
        format!("from {import}\nfrom helper import fetch, token\n\ndef go():\n    return {ctor}\n");
    let found = rules(&[("helper.py", HELPER), ("agent.py", &code)]);
    (code, found)
}

#[test]
fn external_content_in_a_constructor_instruction_is_injection() {
    for (import, ctor) in CTORS {
        let (code, found) = scan_ctor(import, ctor, "fetch()");
        assert!(found.iter().any(|r| r == "AGL301"), "{code}: {found:?}");
    }
}

#[test]
fn secret_in_a_constructor_instruction_is_reported() {
    for (import, ctor) in CTORS {
        let (code, found) = scan_ctor(import, ctor, "token()");
        assert!(found.iter().any(|r| r == "AGL202"), "{code}: {found:?}");
    }
}

#[test]
fn constant_constructor_instruction_is_clean() {
    for (import, ctor) in CTORS {
        let (code, found) = scan_ctor(import, ctor, "'be brief'");
        assert!(
            !found.iter().any(|r| r == "AGL301" || r == "AGL202"),
            "{code}: {found:?}"
        );
    }
}

#[test]
fn callable_instructions_returning_external_content_are_injection() {
    let code = "from agents import Agent\nfrom helper import fetch\n\ndef make(ctx, agent):\n    return fetch()\n\ndef go():\n    return Agent(name='a', instructions=make)\n";
    let found = rules(&[("helper.py", HELPER), ("agent.py", code)]);
    assert!(found.iter().any(|r| r == "AGL301"), "{found:?}");
}
