//! End-to-end: a model result that reaches a shell sink on the next loop iteration is found.

mod common;
use std::{fs, process::Command};

const LOOP_CARRIED: &str = concat!(
    "import subprocess\n",
    "from openai import OpenAI\n",
    "client = OpenAI()\n\n",
    "def run():\n",
    "    cmd = 'echo start'\n",
    "    for _ in range(3):\n",
    "        subprocess.run(cmd, shell=True)\n",
    "        cmd = client.responses.create(model='x', input='x').output_text\n",
);

fn rules() -> Vec<String> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    fs::write(dir.path().join("app.py"), LOOP_CARRIED).expect("write project");
    let mut command = Command::new(env!("CARGO_BIN_EXE_agentcanary"));
    command
        .args(["check", "--format", "json", "."])
        .current_dir(dir.path());
    let output = command.output().expect("run scanner");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|f| f["rule_id"].as_str().expect("rule").to_owned())
        .collect()
}

#[test]
fn finds_the_loop_carried_model_output_flow() {
    assert!(rules().iter().any(|id| id == "ORG101"));
}

fn scan_graph(code: &str) -> Vec<String> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    fs::write(dir.path().join("app.py"), code).expect("write project");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--format", "json", "."])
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

const HEAD: &str = "import subprocess\nfrom openai import OpenAI\nclient = OpenAI()\n\ndef run(allowed):\n    out = client.responses.create(model='x', input='x').output_text\n";

#[test]
fn boolean_kill_in_the_graph_engine() {
    let guarded =
        format!("{HEAD}    if out in allowed:\n        subprocess.run('ls', shell=True)\n");
    assert!(!scan_graph(&guarded).iter().any(|id| id == "ORG101"));
    let verdict = format!("{HEAD}    subprocess.run(str(out in allowed), shell=True)\n");
    assert!(!scan_graph(&verdict).iter().any(|id| id == "ORG101"));
    let direct = format!("{HEAD}    subprocess.run(out, shell=True)\n");
    assert!(scan_graph(&direct).iter().any(|id| id == "ORG101"));
}

#[test]
fn tool_param_reaches_a_sink_in_the_graph_engine() {
    let code = "import subprocess\nfrom pydantic_ai import Agent\n\nagent = Agent('openai:gpt-5')\n\n@agent.tool_plain\ndef run(cmd: str) -> str:\n    subprocess.run(cmd, shell=True)\n    return 'ok'\n";
    assert!(scan_graph(code).iter().any(|id| id == "ORG101"));
}

#[test]
fn secret_into_a_log_in_the_graph_engine() {
    let code = "import logging\nimport os\n\ndef f():\n    key = os.environ['API_KEY']\n    logging.info(key)\n";
    assert!(scan_graph(code).iter().any(|id| id == "ORG203"));
}
