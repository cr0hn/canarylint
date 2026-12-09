//! End-to-end checks that tools reaching a high-impact operation (datastore wipe, cloud
//! destruction, money movement, IAM change, package install) are AGL401 without approval and
//! clean with it, over `tests/frameworks/high-impact/`.
use std::process::Command;

/// `(rule, file name, line)` triples reported for one fixture directory.
fn findings(variant: &str) -> Vec<(String, String, u64)> {
    let path = format!(
        "{}/../../tests/frameworks/high-impact/{variant}",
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
        .map(|f| {
            (
                f["rule_id"].as_str().expect("rule").to_owned(),
                f["path"]
                    .as_str()
                    .unwrap_or_default()
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
                f["start"]["line"].as_u64().expect("line"),
            )
        })
        .collect()
}

#[test]
fn unapproved_high_impact_tools_are_reported() {
    let found = findings("vulnerable");
    for file in [
        "wipe_cache.py",
        "delete_bucket.py",
        "refund.py",
        "grant_admin.py",
    ] {
        assert!(
            found.contains(&("AGL401".to_owned(), file.to_owned(), 7)),
            "{file}: {found:?}"
        );
    }
    // Installing a package runs its code: a capability (AGL418), not destruction.
    assert!(found.contains(&("AGL418".to_owned(), "install_package.py".to_owned(), 7)));
    assert_eq!(found.len(), 5, "{found:?}");
}

#[test]
fn approved_high_impact_tools_are_clean() {
    let found = findings("fixed");
    assert!(found.is_empty(), "{found:?}");
}
