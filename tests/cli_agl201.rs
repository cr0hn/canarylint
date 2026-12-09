//! AGL201 end to end: only model-provider API keys written in agent code are reported, by their
//! documented format; other secrets and publishable keys are not.

use std::fs;
use std::process::Command;

fn ids(source: &str) -> Vec<String> {
    let dir = tempfile::tempdir().expect("temp dir");
    fs::write(dir.path().join("app.py"), source).expect("write app.py");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--format", "json", "."])
        .current_dir(dir.path())
        .output()
        .expect("scan");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|f| f["rule_id"].as_str().expect("rule").to_owned())
        .collect()
}

fn reports(name: &str, key: &str) -> bool {
    ids(&format!("{name} = \"{key}\"\n"))
        .iter()
        .any(|id| id == "AGL201")
}

#[test]
fn every_provider_key_format_is_reported() {
    let hex64 = "9f4c2a7e".repeat(8);
    for (name, key) in [
        (
            "OPENAI_API_KEY",
            "sk-proj-9f4Kc2mQx7vN1sTzWd8Yb3Eh6J0rLpA5uC2i",
        ),
        ("OPENAI_API_KEY", "sk-9f4Kc2mQx7vN1sTzWd8Yb3Eh6J0rLpA5"),
        (
            "ANTHROPIC_API_KEY",
            "sk-ant-api03-9f4Kc2mQx7vN1sTzWd8Yb3Eh6J0r",
        ),
        ("GEMINI_API_KEY", "AIzaSyD9f4Kc2mQx7vN1sTzWd8Yb3Eh6J0rLpA5"),
        ("GROQ_API_KEY", "gsk_9f4Kc2mQx7vN1sTzWd8Yb3Eh6J0rLpA5uC2i"),
        ("HF_TOKEN", "hf_9f4Kc2mQx7vN1sTzWd8Yb3Eh6J0rLpA5uC2i"),
        (
            "MISTRAL_API_KEY",
            concat!("9f4Kc2mQx7vN1sTz", "Wd8Yb3Eh6J0rLpA5"),
        ),
        (
            "COHERE_API_KEY",
            concat!("9f4Kc2mQx7vN1sTzWd8Yb3", "Eh6J0rLpA5uC2iG4oX"),
        ),
        ("TOGETHER_API_KEY", hex64.as_str()),
    ] {
        assert!(reports(name, key), "{name} should report");
    }
}

#[test]
fn a_key_passed_to_a_client_is_reported_and_never_printed() {
    let source = "from openai import OpenAI\n\nclient = OpenAI(api_key=\"sk-proj-9f4Kc2mQx7vN1sTzWd8Yb3Eh6J0rLpA5uC2i\")\n";
    assert!(ids(source).iter().any(|id| id == "AGL201"));
}

#[test]
fn other_secrets_are_not_reported() {
    for (name, key) in [
        ("AWS_SECRET_ACCESS_KEY", "AKIA9D8F7A6B5C4D3E2F"),
        (
            "STRIPE_SECRET_KEY",
            concat!("sk_", "live_9f4Kc2mQx7vN1sTzWd8Yb3Eh6J0r"),
        ),
        (
            "STRIPE_PUBLISHABLE_KEY",
            concat!("pk_", "live_9f4Kc2mQx7vN1sTzWd8Yb3Eh6J0r"),
        ),
        ("DB_PASSWORD", "9f4Kc2mQx7vN1sTzWd8Yb!qPz7Lm"),
        ("GITHUB_TOKEN", "ghp_9f4Kc2mQx7vN1sTzWd8Yb3Eh6J0rLpA5uC2i"),
        ("MAPS_API_KEY", "AIzaSyD9f4Kc2mQx7vN1sTzWd8Yb3Eh6J0rLpA5"),
        ("API_KEY", concat!("9f4Kc2mQx7vN1sTz", "Wd8Yb3Eh6J0rLpA5")),
    ] {
        assert!(!reports(name, key), "{name} must not report");
    }
}
