//! A version note names only frameworks the scanned file imports.

use std::process::Command;

/// The OpenAI Agents example has no crewai import: no "version of crewai" note.
#[test]
fn support_bot_has_no_note_about_crewai() {
    let example = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/support-bot");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", example])
        .output()
        .expect("agentcanary binary runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("AGL"), "findings expected: {stdout}");
    assert!(!stdout.contains("crewai"), "stdout: {stdout}");
}
