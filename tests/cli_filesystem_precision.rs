//! End-to-end: ORG104 counts only the path argument of a filesystem access, never the data
//! written, and credits real file-name sanitizers.

mod common;
use std::{fs, process::Command};

fn reports_agl104(body: &str) -> bool {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    let source = format!(
        "import io, pathlib\nfrom openai import OpenAI\nfrom werkzeug.utils import secure_filename\n\
         client = OpenAI()\ndef run():\n    out = client.responses.create(model='x', input='x').output_text\n{body}"
    );
    fs::write(dir.path().join("app.py"), source).expect("write project");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--preview", "--select", "ORG104", "."])
        .current_dir(dir.path())
        .output()
        .expect("run scanner");
    String::from_utf8_lossy(&output.stdout).contains("ORG104")
}

#[test]
fn model_chosen_path_is_reported() {
    assert!(reports_agl104("    open(out, 'r')\n"));
    assert!(reports_agl104(
        "    open('/tmp/' + out, 'wb').write(b'x')\n"
    ));
}

#[test]
fn written_content_is_not_a_path() {
    assert!(!reports_agl104("    open('/tmp/fixed', 'w').write(out)\n"));
    assert!(!reports_agl104(
        "    pathlib.Path('/tmp/fixed').write_text(out)\n"
    ));
    assert!(!reports_agl104(
        "    pathlib.Path('/tmp/fixed').write_bytes(out.encode())\n"
    ));
    assert!(!reports_agl104(
        "    buffer = io.StringIO()\n    buffer.write(out)\n"
    ));
}

#[test]
fn file_name_sanitizer_clears_the_path() {
    assert!(!reports_agl104(
        "    open('/tmp/' + secure_filename(out), 'wb')\n"
    ));
}

fn reports_in_project(helpers: &str, body: &str) -> bool {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    let source = format!(
        "import os\nfrom pathlib import Path\nfrom openai import OpenAI\nclient = OpenAI()\nROOT = Path('/srv/data').resolve()\n\
         {helpers}\ndef run():\n    out = client.responses.create(model='x', input='x').output_text\n{body}"
    );
    fs::write(dir.path().join("app.py"), source).expect("write project");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--preview", "--select", "ORG104", "."])
        .current_dir(dir.path())
        .output()
        .expect("run scanner");
    String::from_utf8_lossy(&output.stdout).contains("ORG104")
}

#[test]
fn int_annotated_parameter_is_not_a_path_origin() {
    let helper = "def record(user_id: int):\n    return open(f'/srv/data/{user_id}.json')\n\
                  def record_any(user_id):\n    return open(f'/srv/data/{user_id}.json')\n";
    assert!(!reports_in_project(helper, "    record(out)\n"));
    assert!(reports_in_project(helper, "    record_any(out)\n"));
}

#[test]
fn resolved_path_confined_by_a_root_check_is_not_reported() {
    for check in [
        "    p = (ROOT / out).resolve()\n    if not p.is_relative_to(ROOT):\n        raise ValueError(out)\n",
        "    p = os.path.realpath(os.path.join('/srv/data', out))\n    if not p.startswith('/srv/data/'):\n        raise ValueError(out)\n",
        "    p = os.path.realpath(os.path.join('/srv/data', out))\n    if os.path.commonpath(['/srv/data', p]) != '/srv/data':\n        raise ValueError(out)\n",
        "    p = (ROOT / out).resolve()\n    if p != ROOT and ROOT not in p.parents:\n        raise ValueError(out)\n",
    ] {
        assert!(
            !reports_in_project("", &format!("{check}    open(p)\n")),
            "{check}"
        );
    }
}

#[test]
fn lexical_prefix_check_is_not_confinement() {
    // Not resolved: `..` and symlinks defeat a plain prefix test.
    assert!(reports_in_project(
        "",
        "    p = os.path.join('/srv/data', out)\n    if not p.startswith('/srv/data/'):\n        raise ValueError(out)\n    open(p)\n"
    ));
    // The check is on a different value than the one opened.
    assert!(reports_in_project(
        "",
        "    p = (ROOT / out).resolve()\n    q = ROOT / out\n    if not p.is_relative_to(ROOT):\n        raise ValueError(out)\n    open(q)\n"
    ));
}
