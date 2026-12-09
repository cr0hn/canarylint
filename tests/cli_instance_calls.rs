//! End-to-end: project methods called on instances other than `self` (constructor results,
//! `self.<attr> = Class()`, base-class methods), in one file and across imports.

mod common;
use std::{fs, process::Command};

const MODEL: &str = "client.responses.create(model='x', input='x').output_text";
const CLIENT: &str = "from openai import OpenAI\nclient = OpenAI()\n";
const BOX: &str = "import subprocess\n\nclass Box:\n    def run(self, c):\n        subprocess.run(c, shell=True)\n";

/// Writes `files` (path, content) into a temporary project, scans it and returns
/// `(rule, file)` per finding.
fn scan(files: &[(&str, &str)]) -> Vec<(String, String)> {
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
            )
        })
        .collect()
}

fn hits<'a>(found: &'a [(String, String)], rule: &str) -> Vec<&'a str> {
    found
        .iter()
        .filter(|(id, _)| id == rule)
        .map(|(_, file)| file.as_str())
        .collect()
}

fn app(prefix: &str, body: &str) -> String {
    format!("{prefix}\n{CLIENT}\ndef main():\n    out = {MODEL}\n{body}")
}

#[test]
fn chained_constructor_call_reaches_the_shell() {
    let code = app(BOX, "    Box().run(out)\n");
    let found = scan(&[("app.py", &code)]);
    assert_eq!(hits(&found, "ORG101").len(), 1, "{found:?}");
}

#[test]
fn variable_holding_an_instance_reaches_the_shell() {
    let code = app(BOX, "    t = Box()\n    t.run(out)\n");
    let found = scan(&[("app.py", &code)]);
    assert_eq!(hits(&found, "ORG101").len(), 1, "{found:?}");
}

#[test]
fn instance_attribute_set_in_another_method_reaches_the_shell() {
    let code = format!(
        "{BOX}\n{CLIENT}\nclass App:\n    def __init__(self):\n        self.helper = Box()\n\n    def go(self):\n        out = {MODEL}\n        self.helper.run(out)\n"
    );
    let found = scan(&[("app.py", &code)]);
    assert_eq!(hits(&found, "ORG101").len(), 1, "{found:?}");
}

#[test]
fn method_inherited_from_a_base_class_reaches_the_shell() {
    let code = app(
        &format!("{BOX}\nclass Child(Box):\n    pass\n"),
        "    Child().run(out)\n",
    );
    let found = scan(&[("app.py", &code)]);
    assert_eq!(hits(&found, "ORG101").len(), 1, "{found:?}");
}

#[test]
fn instance_of_an_imported_class_reaches_the_shell() {
    let found = scan(&[
        ("box.py", BOX),
        (
            "app.py",
            &app("from box import Box", "    Box().run(out)\n"),
        ),
    ]);
    assert_eq!(hits(&found, "ORG101"), ["box.py"], "{found:?}");
}

#[test]
fn imported_base_class_method_through_an_instance_variable_reaches_the_shell() {
    let found = scan(&[
        ("box.py", BOX),
        (
            "app.py",
            &app(
                "import box\n\nclass Mine(box.Box):\n    pass\n",
                "    t = Mine()\n    t.run(out)\n",
            ),
        ),
    ]);
    assert_eq!(hits(&found, "ORG101"), ["box.py"], "{found:?}");
}

#[test]
fn instance_of_an_unrelated_type_does_not_reach_the_shell() {
    let code = app(
        &format!("{BOX}\nclass Other:\n    def run(self, c):\n        return c\n"),
        "    t = Other()\n    t.run(out)\n",
    );
    let found = scan(&[("app.py", &code)]);
    assert!(hits(&found, "ORG101").is_empty(), "{found:?}");
}

#[test]
fn receiver_returned_by_a_project_method_reaches_the_shell() {
    let code = format!(
        "{BOX}\n{CLIENT}\nclass App:\n    def pick(self):\n        return Box()\n\n    def go(self):\n        out = {MODEL}\n        self.pick().run(out)\n"
    );
    let found = scan(&[("app.py", &code)]);
    assert_eq!(hits(&found, "ORG101").len(), 1, "{found:?}");
}

#[test]
fn receiver_returned_as_one_of_two_classes_reaches_every_candidate() {
    let code = format!(
        "{BOX}\nclass Quiet:\n    def run(self, c):\n        print(c)\n\n{CLIENT}\nflag = True\n\nclass App:\n    quiet: Quiet = Quiet()\n    loud: Box = Box()\n\n    def pick(self):\n        return self.quiet if flag else self.loud\n\n    def go(self):\n        out = {MODEL}\n        runner = self.pick()\n        runner.run(out)\n"
    );
    let found = scan(&[("app.py", &code)]);
    assert_eq!(hits(&found, "ORG101").len(), 1, "{found:?}");
}

#[test]
fn receiver_returned_by_a_module_function_reaches_the_shell() {
    let code = app(
        &format!("{BOX}\ndef make():\n    return Box()\n"),
        "    make().run(out)\n",
    );
    let found = scan(&[("app.py", &code)]);
    assert_eq!(hits(&found, "ORG101").len(), 1, "{found:?}");
}
