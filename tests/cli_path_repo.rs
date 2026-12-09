//! End-to-end: `pathlib.Path` keeps the origin of its argument through `/`, `joinpath` and
//! `resolve`, a path receiver is a filesystem sink, and GitPython write calls are sinks.

mod common;
use std::{fs, process::Command};

fn rules(body: &str) -> Vec<String> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    let source = format!(
        "import git\nfrom pathlib import Path\nfrom mcp.server.fastmcp import FastMCP\n\
         mcp = FastMCP('x')\n@mcp.tool()\ndef tool(name: str, files: list[str]) -> str:\n{body}\n    return 'ok'\n"
    );
    fs::write(dir.path().join("app.py"), source).expect("write project");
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
        .map(|f| f["rule_id"].as_str().expect("rule").to_owned())
        .collect()
}

fn has(body: &str) -> bool {
    rules(body).iter().any(|id| id == "ORG104")
}

#[test]
fn path_values_keep_the_origin_into_file_sinks() {
    for body in [
        "    return (Path(name) / 'a.txt').read_text()",
        "    Path(name).resolve().joinpath('x').write_text('hi')",
        "    p = Path(name)\n    p.unlink()",
        "    open(Path(name))",
        "    git.Repo.init(str(Path(name)))",
    ] {
        assert!(has(body), "{body}");
    }
}

#[test]
fn a_fixed_path_is_not_a_finding() {
    assert!(!has("    return (Path('/srv/data') / 'a.txt').read_text()"));
}

#[test]
fn gitpython_write_calls_are_sinks() {
    for body in [
        "    repo = git.Repo(name)\n    repo.index.add(files)",
        "    repo = git.Repo('.')\n    repo.git.add(name)",
        "    repo = git.Repo('.')\n    repo.git.checkout(name)",
    ] {
        assert!(has(body), "{body}");
    }
}
