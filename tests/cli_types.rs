//! End-to-end: ty types a receiver the name resolver cannot, through the scan root's `.venv`.

mod common;
use std::{fs, path::Path, process::Command};

/// A local subclass of the fake-stub `openai.OpenAI`: its `chat.completions.create` is a model call.
const SUBCLASS: &str = concat!(
    "import os\n",
    "from openai import OpenAI\n\n\n",
    "class MyClient(OpenAI):\n",
    "    pass\n\n\n",
    "class Bot:\n",
    "    def __init__(self):\n",
    "        self.client = MyClient()\n\n",
    "    def run(self, q):\n",
    "        out = self.client.chat.completions.create(model='x', messages=[q])\n",
    "        os.system(out.content)\n",
);

/// The same call on an untyped parameter: unknown is not a model call and not a finding.
const UNTYPED: &str = concat!(
    "import os\n\n\n",
    "def run(thing, q):\n",
    "    out = thing.chat.completions.create(model='x', messages=[q])\n",
    "    os.system(out.content)\n",
);

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("mkdir");
    for entry in fs::read_dir(from).expect("read fixture") {
        let entry = entry.expect("entry");
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).expect("copy");
        }
    }
}

fn rules(code: &str) -> Vec<String> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    fs::write(dir.path().join("app.py"), code).expect("write project");
    let env = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/types/env");
    copy_dir(&env, &dir.path().join(".venv"));
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--type-inference", "--format", "json", "."])
        .env_remove("VIRTUAL_ENV")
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

#[test]
fn subclass_of_a_stub_client_is_a_model_source() {
    assert_eq!(rules(SUBCLASS), vec!["ORG101"]);
}

#[test]
fn untyped_receiver_is_no_finding() {
    assert_eq!(rules(UNTYPED), Vec::<String>::new());
}
