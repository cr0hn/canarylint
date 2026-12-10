//! An extension binary built on `main_with` (e.g. `canarylint-pro`) names
//! itself in `--version` and `--help`, taken from the executable name.
use std::process::Command;

#[test]
fn binary_names_itself_after_its_executable() {
    let dir = std::env::temp_dir().join(format!("canarylint-name-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let copy = dir.join("canarylint-pro");
    std::fs::copy(env!("CARGO_BIN_EXE_canarylint"), &copy).expect("copy binary");
    let version = Command::new(&copy)
        .arg("--version")
        .output()
        .expect("run copy");
    let help = Command::new(&copy)
        .arg("--help")
        .output()
        .expect("run copy");
    std::fs::remove_dir_all(&dir).expect("clean temp dir");
    assert!(String::from_utf8_lossy(&version.stdout).starts_with("canarylint-pro "));
    assert!(String::from_utf8_lossy(&help.stdout).contains("Usage: canarylint-pro"));

    let original = Command::new(env!("CARGO_BIN_EXE_canarylint"))
        .arg("--version")
        .output()
        .expect("run original");
    assert!(String::from_utf8_lossy(&original.stdout).starts_with("canarylint "));
}
