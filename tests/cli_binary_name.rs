//! An extension binary built on `main_with` (e.g. `agentcanary-pro`) names
//! itself in `--version` and `--help`, taken from the executable name.
use std::process::Command;

#[test]
fn binary_names_itself_after_its_executable() {
    let dir = std::env::temp_dir().join(format!("agentcanary-name-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let copy = dir.join("agentcanary-pro");
    std::fs::copy(env!("CARGO_BIN_EXE_agentcanary"), &copy).expect("copy binary");
    let version = Command::new(&copy)
        .arg("--version")
        .output()
        .expect("run copy");
    let help = Command::new(&copy)
        .arg("--help")
        .output()
        .expect("run copy");
    std::fs::remove_dir_all(&dir).expect("clean temp dir");
    assert!(String::from_utf8_lossy(&version.stdout).starts_with("agentcanary-pro "));
    assert!(String::from_utf8_lossy(&help.stdout).contains("Usage: agentcanary-pro"));

    let original = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .arg("--version")
        .output()
        .expect("run original");
    assert!(String::from_utf8_lossy(&original.stdout).starts_with("agentcanary "));
}
