//! End-to-end evidence that `package:` / `versions:` gate spec entries by the project's
//! installed version, and that `inventory` reports the detected framework versions.

mod common;

use std::{fs, path::Path, process::Command};

const AGENT: &str = "import mydb\nfrom agents import Agent, Runner\n\nagent = Agent(name='a')\n\n\n\
async def run(topic):\n    result = await Runner.run(agent, topic)\n    out = result.final_output\n    mydb.run(f'select {out}')\n";

/// A sink that exists only from mydb 2.0.
const GATED_SINK: &str = "spec:
  sinks:
    - id: mydb.run
      call: mydb.run
      kind: sql
      arg: { pos: 0 }
      package: MyDB
      versions: '>=2.0'
";

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("temporary project");
    fs::write(dir.path().join("agent.py"), AGENT).expect("agent");
    fs::write(
        dir.path().join("agentcanary-rules.yaml"),
        format!("{}{GATED_SINK}", common::rules_yaml()),
    )
    .expect("rules");
    for (name, text) in files {
        fs::write(dir.path().join(name), text).expect("fixture");
    }
    dir
}

fn run(dir: &Path, command: &str) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args([command, "--format", "json"])
        .arg(dir)
        .output()
        .expect("run");
    serde_json::from_slice(&output.stdout).expect("json report")
}

/// The ORG103 finding, if any.
fn sql_finding(report: &serde_json::Value) -> Option<&serde_json::Value> {
    report["findings"]
        .as_array()?
        .iter()
        .find(|f| f["rule_id"] == "ORG103")
}

#[test]
fn old_version_drops_the_gated_sink() {
    let dir = project(&[("requirements.txt", "mydb==1.9.0\n")]);
    assert!(sql_finding(&run(dir.path(), "check")).is_none());
}

#[test]
fn new_version_applies_the_gated_sink_without_a_note() {
    let dir = project(&[(
        "uv.lock",
        "[[package]]\nname = \"mydb\"\nversion = \"2.1.0\"\n",
    )]);
    let report = run(dir.path(), "check");
    assert!(sql_finding(&report).is_some(), "{report}");
}

#[test]
fn unknown_version_applies_with_the_evidence_note() {
    let dir = project(&[]);
    let report = run(dir.path(), "check");
    assert!(sql_finding(&report).is_some(), "{report}");
}

#[test]
fn venv_beats_the_lockfile() {
    let meta = "Metadata-Version: 2.1\nName: mydb\nVersion: 1.0.0\n\n";
    let dir = project(&[(
        "uv.lock",
        "[[package]]\nname = \"mydb\"\nversion = \"2.1.0\"\n",
    )]);
    let info = dir
        .path()
        .join(".venv/lib/python3.12/site-packages/mydb-1.0.0.dist-info");
    fs::create_dir_all(&info).expect("dist-info");
    fs::write(info.join("METADATA"), meta).expect("metadata");
    fs::write(dir.path().join(".venv/pyvenv.cfg"), "home = /usr/bin\n").expect("cfg");
    let report = run(dir.path(), "check");
    assert!(
        sql_finding(&report).is_none(),
        "venv 1.0.0 must win over uv.lock 2.1.0"
    );
}

#[test]
fn inventory_lists_framework_packages_and_their_source() {
    let dir = project(&[
        ("requirements.txt", "openai==0.28.1\nmydb==1.0\n"),
        (
            "pyproject.toml",
            "[project]\ndependencies = [\"anthropic>=0.3\"]\n",
        ),
    ]);
    let report = run(dir.path(), "inventory");
    let packages = report["packages"].as_array().expect("packages");
    let find = |name: &str| packages.iter().find(|p| p["package"] == name);
    let openai = find("openai").expect("openai");
    assert_eq!(openai["version"], "0.28.1");
    assert_eq!(openai["source"], "requirements.txt");
    let anthropic = find("anthropic").expect("anthropic");
    assert_eq!(anthropic["version"], ">=0.3");
    assert_eq!(anthropic["source"], "pyproject.toml");
    assert!(find("mydb").is_none(), "only framework packages are listed");
}
