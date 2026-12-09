//! End-to-end checks for AGL419, AGL420 and AGL421 over `tests/frameworks/agl41x/`: per
//! framework, the finding fixture reports the rule and the clean twin does not.
use std::process::Command;

fn rules(rule_dir: &str, file: &str) -> Vec<String> {
    let path = format!(
        "{}/../../tests/frameworks/{rule_dir}/{file}",
        env!("CARGO_MANIFEST_DIR")
    );
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--preview", "--format", "json", &path])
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

fn check(rule: &str, frameworks: &[&str], findings: usize) {
    let dir = rule.to_lowercase();
    for framework in frameworks {
        let finding = rules(&dir, &format!("{framework}_finding.py"));
        assert_eq!(
            finding.iter().filter(|r| *r == rule).count(),
            findings,
            "{rule} {framework}: {finding:?}"
        );
        let clean = rules(&dir, &format!("{framework}_clean.py"));
        assert!(
            !clean.iter().any(|r| r == rule),
            "{rule} {framework}: {clean:?}"
        );
    }
}

#[test]
fn agl419_reports_every_tool_loaded_at_once() {
    check("AGL419", &["openai", "claude_sdk"], 1);
    check("AGL419", &["langchain"], 2);
}

#[test]
fn agl420_reports_a_subagent_without_its_own_tools() {
    check("AGL420", &["claude_sdk"], 1);
}

#[test]
fn agl421_reports_remote_code_without_a_revision() {
    check("AGL421", &["sentence_transformers"], 1);
    check("AGL421", &["transformers"], 2);
}
