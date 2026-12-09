//! End-to-end: input an HTTP client sends to the application's own API (FastAPI route
//! parameters, Flask's `request` proxy) is an origin for the classic sinks, reported as
//! "HTTP request input"; a request value composed under a fixed base stays silent.

mod common;
use std::{fs, process::Command};

/// `(rule, line, message)` of every finding for `source` saved as `app.py`.
fn findings(source: &str) -> Vec<(String, u64, String)> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    fs::write(dir.path().join("app.py"), source).expect("write project");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--preview", "--format", "json"])
        .arg(dir.path())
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
                f["start"]["line"].as_u64().expect("line"),
                f["message"].as_str().expect("message").to_owned(),
            )
        })
        .collect()
}

const APP: &str = "\
import os
import requests
from fastapi import APIRouter
from flask import Flask, request

router = APIRouter()
app = Flask(__name__)
BASE = '/srv/data'


@router.get('/fetch')
def fetch(url: str):
    return requests.get(url, timeout=5).text


@app.route('/run')
def run():
    os.system(request.args.get('cmd'))


@router.get('/clip')
def clip(clip_id: str):
    with open(BASE + '/' + clip_id + '.mp4', 'rb') as fh:
        return fh.read()
";

#[test]
fn http_input_reaches_network_and_shell_but_not_a_composed_path() {
    let found = findings(APP);
    let http = |rule: &str, line: u64| {
        found
            .iter()
            .any(|(r, l, m)| r == rule && *l == line && m.contains("http-input"))
    };
    assert!(http("ORG105", 13), "{found:?}");
    assert!(http("ORG101", 18), "{found:?}");
    assert!(
        found
            .iter()
            .all(|(rule, line, _)| !(rule == "ORG104" && *line == 23)),
        "{found:?}"
    );
}

const FALSE_FRIENDS: &str = "\
import os
from pathlib import Path
from typing import Set
from fastapi import APIRouter, WebSocket

router = APIRouter()
active: Set[WebSocket] = set()


@router.websocket('/ws')
async def ws(websocket: WebSocket):
    active.remove(websocket)


@router.get('/a')
async def a(name: str):
    open(Path(f'/tmp/{name}'))


@router.get('/b')
async def b(name: str):
    open(os.path.join('/tmp', name))


@router.get('/c')
async def c(name: str):
    open(Path(name))


@router.delete('/d')
async def d(name: str):
    target = (Path('/srv') / name).resolve()
    try:
        target.relative_to(Path('/srv').resolve())
    except ValueError as exc:
        raise RuntimeError('escapes') from exc
    target.unlink()
";

#[test]
fn composed_paths_builtin_containers_and_confined_paths_stay_silent() {
    let found = findings(FALSE_FRIENDS);
    let lines: Vec<u64> = found.iter().map(|(_, l, _)| *l).collect();
    assert_eq!(lines, vec![27], "{found:?}");
}
