//! Adapter for deployment and control hazards that do not belong to one agent framework.
//!
//! Four call-shape checks, each reported as a `Fact::FrameworkRisk`:
//!
//! - `app.cors-wildcard-credentials`: a CORS setup (`CORSMiddleware`, Flask-CORS `CORS` or
//!   `cross_origin`) that allows every origin (`allow_origins` or `origins` holding `"*"`) and
//!   credentials (`allow_credentials` or `supports_credentials` set to `True`) in one call.
//! - `app.public-tunnel`: a public tunnel opened by the application: `pyngrok`/`ngrok` connect or
//!   forward, `flask_ngrok.run_with_ngrok`, `pycloudflared.try_cloudflare`, a spawned
//!   `ngrok http` / `cloudflared tunnel` command, or Gradio `launch(share=True)`.
//! - `app.safety-filter-disabled`: a Gemini safety threshold set to `BLOCK_NONE` (or
//!   `HarmBlockThreshold.OFF`) in a file that configures `safety_settings`.
//! - `app.guardrail-file-write`: a tool function that opens a guardrail, policy or agent
//!   instruction file for writing (`open(path, "w")`, `Path(path).write_text(...)`).
//!
//! The ideas come from `AutonomyProof` (`Apache-2.0`, see the NOTICE file); the implementation is
//! written for this engine.

use agentcanary_core::ir::{Fact, Model};
use agentcanary_core::model::{SourceId, Span};
use agentcanary_python::CallInfo;
use std::collections::HashMap;

use crate::recognize::{FileContext, SeenCall};
use crate::{Adapter, AdapterInput, MarkMaps};

/// Framework name written on every fact of this adapter.
const FRAMEWORK: &str = "app";

/// Written callee paths (import-resolved, dot-aligned suffixes) that open a public tunnel.
const TUNNEL_CALLS: &[&str] = &[
    "pyngrok.ngrok.connect",
    "ngrok.connect",
    "ngrok.forward",
    "ngrok.listen",
    "flask_ngrok.run_with_ngrok",
    "pycloudflared.try_cloudflare",
];

/// Process-spawning calls whose command string can start a tunnel client.
const SPAWN_CALLS: &[&str] = &[
    "subprocess.run",
    "subprocess.Popen",
    "subprocess.call",
    "subprocess.check_call",
    "subprocess.check_output",
    "os.system",
    "os.popen",
];

/// Substrings of a spawned command that start a tunnel.
const TUNNEL_COMMANDS: &[&str] = &[
    "ngrok http",
    "ngrok tcp",
    "cloudflared tunnel",
    "\"ngrok\", \"http\"",
];

/// Substrings (lower case) of a path that name a guardrail, a policy or an agent instruction file.
const GUARDRAIL_MARKERS: &[&str] = &[
    ".github/workflows",
    ".claude/",
    "claude.md",
    "agents.md",
    ".cursorrules",
    "guardrail",
    "system_prompt",
    "policy",
    "policies",
    "approval",
    "permissions",
    "agentcanary",
];

/// Deployment and control hazard adapter.
#[derive(Debug)]
pub struct ExposureAdapter;

impl Adapter for ExposureAdapter {
    fn id(&self) -> &'static str {
        "exposure"
    }

    fn mark(
        &self,
        _engine: &mut agentcanary_python::Engine,
        _context: &crate::recognize::Context,
        _marks: &MarkMaps,
    ) {
    }

    fn run(&self, input: &AdapterInput, model: &mut Model) {
        // Engine calls grouped by file once, instead of a scan of every call per file.
        let mut by_source: HashMap<SourceId, Vec<&CallInfo>> = HashMap::new();
        for ((source, _), call) in input.calls {
            by_source.entry(*source).or_default().push(call);
        }
        for file in &input.context.files {
            for call in &file.calls {
                cors(file, call, model);
                tunnel(file, call, model);
            }
            safety_filter(file, model);
            let calls = by_source.get(&file.source).map_or(&[][..], Vec::as_slice);
            guardrail_writes(file, calls, model);
            for call in calls {
                gradio_share(file, call, model);
            }
        }
    }
}

fn risk(file: &FileContext, span: Span, check: &str, detail: String, model: &mut Model) {
    model.facts.push(Fact::FrameworkRisk {
        span,
        source: file.source,
        framework: FRAMEWORK.to_owned(),
        check: check.to_owned(),
        detail,
    });
}

/// The right-hand side of a module-level `name = value` line, so `origins = ["*"]` followed by
/// `allow_origins=origins` is read through. Single-line values only.
// shortcut: one-line module constants only, no scoping; upgrade when a real project needs more.
fn module_value<'a>(file: &'a FileContext, name: &str) -> Option<&'a str> {
    file.text.lines().find_map(|line| {
        let rest = line.strip_prefix(name)?.trim_start().strip_prefix('=')?;
        (!rest.starts_with('=')).then(|| rest.trim())
    })
}

/// The value text of an argument: itself, or the module constant it names.
fn value_text(file: &FileContext, span: Span) -> Option<&str> {
    let text = file.text_of(span)?.trim();
    let is_name = !text.is_empty() && text.chars().all(|c| c.is_alphanumeric() || c == '_');
    if is_name {
        module_value(file, text).or(Some(text))
    } else {
        Some(text)
    }
}

/// True when a value text is `"*"` or a list or tuple holding `"*"`.
fn has_wildcard(text: &str) -> bool {
    text.trim_matches(|c: char| "[]() ".contains(c))
        .split(',')
        .any(|item| item.trim().trim_matches(['"', '\'']) == "*" && item.trim().len() == 3)
}

fn is_true(file: &FileContext, call: &SeenCall, name: &str) -> bool {
    call.kwarg_span(name)
        .and_then(|span| value_text(file, span))
        == Some("True")
}

/// A CORS call that allows every origin and credentials together.
fn cors(file: &FileContext, call: &SeenCall, model: &mut Model) {
    let callee = call.path.as_deref().unwrap_or_default();
    let first_arg = call
        .args
        .first()
        .and_then(|span| file.text_of(*span))
        .unwrap_or_default();
    let named = format!("{callee} {first_arg}").to_lowercase();
    if !named.contains("cors") && !named.contains("cross_origin") {
        return;
    }
    let wildcard = ["allow_origins", "origins"].iter().any(|name| {
        call.kwarg_span(name)
            .and_then(|span| value_text(file, span))
            .is_some_and(has_wildcard)
    });
    let credentials = ["allow_credentials", "supports_credentials"]
        .iter()
        .any(|name| is_true(file, call, name));
    if wildcard && credentials {
        risk(
            file,
            call.span,
            "app.cors-wildcard-credentials",
            "CORS allows every origin (`*`) together with credentials, so any website can make \
             authenticated cross-origin requests to this API"
                .to_owned(),
            model,
        );
    }
}

/// True when `path` ends at `suffix` on a dot boundary.
fn ends_at(path: &str, suffix: &str) -> bool {
    path == suffix || path.ends_with(&format!(".{suffix}"))
}

/// The callee as written, rooted through its import binding when it has one. The adapter tables
/// list only verified framework paths, so `effective` is not used for library calls here.
fn callee(call: &SeenCall) -> &str {
    call.resolved
        .as_deref()
        .or(call.path.as_deref())
        .unwrap_or_default()
}

fn tunnel_detail(what: &str) -> String {
    format!(
        "{what} exposes the agent application through a public tunnel, reachable from the \
         internet without the network's own access control"
    )
}

/// A call that opens a public tunnel to the application.
fn tunnel(file: &FileContext, call: &SeenCall, model: &mut Model) {
    let path = callee(call);
    let text = file.text_of(call.span).unwrap_or_default();
    let what = if let Some(found) = TUNNEL_CALLS.iter().find(|c| ends_at(path, c)) {
        format!("`{found}`")
    } else if SPAWN_CALLS.contains(&path) && TUNNEL_COMMANDS.iter().any(|c| text.contains(c)) {
        "a spawned tunnel client (`ngrok` or `cloudflared`)".to_owned()
    } else {
        return;
    };
    risk(
        file,
        call.span,
        "app.public-tunnel",
        tunnel_detail(&what),
        model,
    );
}

/// `<anything>.launch(share=True)` in a file that uses Gradio. Read from the engine's call facts
/// because the receiver is often a call (`gr.ChatInterface(fn).launch(share=True)`), which the
/// recognition pass does not record.
fn gradio_share(file: &FileContext, call: &CallInfo, model: &mut Model) {
    let shared = call.arguments.iter().any(|argument| {
        argument.name.as_deref() == Some("share") && file.text_of(argument.span) == Some("True")
    });
    if call.method.as_deref() == Some("launch") && shared && file.text.contains("gradio") {
        let what = "Gradio `launch(share=True)`";
        risk(
            file,
            call.span,
            "app.public-tunnel",
            tunnel_detail(what),
            model,
        );
    }
}

/// A Gemini safety threshold set to `BLOCK_NONE`, once per file.
fn safety_filter(file: &FileContext, model: &mut Model) {
    let lower = file.text.to_lowercase();
    if !lower.contains("safety_settings") && !lower.contains("safetysetting") {
        return;
    }
    let mut offset = 0;
    let mut first: Option<Span> = None;
    let mut count = 0;
    for line in file.text.split_inclusive('\n') {
        let code = line.split('#').next().unwrap_or_default();
        for needle in ["BLOCK_NONE", "HarmBlockThreshold.OFF"] {
            if let Some(at) = code.find(needle) {
                count += 1;
                first.get_or_insert(Span::new(offset + at, offset + at + needle.len()));
            }
        }
        offset += line.len();
    }
    if let Some(span) = first {
        risk(
            file,
            span,
            "app.safety-filter-disabled",
            format!(
                "a model safety threshold is set to `BLOCK_NONE` ({count} place(s) in this file), \
                 which turns the provider's content safety filter off"
            ),
            model,
        );
    }
}

/// True when the open mode text writes.
fn writes(mode: &str) -> bool {
    mode.contains(['w', 'a', 'x', '+'])
}

/// `open(path, "w")`: the span of the call and the text of the path it opens.
fn open_target<'a>(file: &'a FileContext, call: &SeenCall) -> Option<(Span, &'a str)> {
    if !matches!(callee(call), "open" | "io.open" | "codecs.open") {
        return None;
    }
    let mode = call
        .args
        .get(1)
        .copied()
        .or_else(|| call.kwarg_span("mode"))
        .and_then(|span| file.text_of(span))
        .unwrap_or_default();
    if !writes(mode) {
        return None;
    }
    Some((call.span, value_text(file, *call.args.first()?)?))
}

/// `Path(path).write_text(...)`: the span of the call and the receiver text, which is the path.
fn method_target<'a>(file: &'a FileContext, call: &CallInfo) -> Option<(Span, &'a str)> {
    if !matches!(call.method.as_deref(), Some("write_text" | "write_bytes")) {
        return None;
    }
    let text = file.text_of(call.span)?;
    let at = text
        .find(".write_text(")
        .or_else(|| text.find(".write_bytes("))?;
    Some((call.span, &text[..at]))
}

/// A tool function that writes a guardrail, policy or instruction file.
fn guardrail_writes(file: &FileContext, calls: &[&CallInfo], model: &mut Model) {
    let tools: Vec<_> = model
        .tools
        .iter()
        .filter_map(|tool| tool.function.clone())
        .filter(|function| function.source == file.source)
        .collect();
    let mut targets: Vec<(Span, &str)> = file
        .calls
        .iter()
        .filter_map(|call| open_target(file, call))
        .collect();
    targets.extend(calls.iter().filter_map(|call| method_target(file, call)));
    targets.sort_by_key(|(span, _)| span.start);
    let mut found = Vec::new();
    for (span, target) in targets {
        let Some(function) = tools
            .iter()
            .find(|f| f.span.start <= span.start && span.end <= f.span.end)
        else {
            continue;
        };
        let lower = target.to_lowercase();
        if let Some(marker) = GUARDRAIL_MARKERS.iter().find(|m| lower.contains(*m)) {
            found.push((span, function.name.clone(), (*marker).to_owned()));
        }
    }
    for (span, name, marker) in found {
        risk(
            file,
            span,
            "app.guardrail-file-write",
            format!(
                "tool `{name}` writes to a file whose path names `{marker}`, so the agent can \
                 rewrite its own guardrails or instructions"
            ),
            model,
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use agentcanary_core::ir::{Fact, Model};
    use agentcanary_python::Engine;

    use crate::run_all;

    fn clean(code: &str) {
        assert_eq!(checks(code), Vec::<String>::new());
    }

    fn checks(code: &str) -> Vec<String> {
        let mut engine = Engine::new();
        engine.add_file("app.py", code);
        let model: Model = run_all(&mut engine, &[]);
        model
            .facts
            .iter()
            .filter_map(|fact| match fact {
                Fact::FrameworkRisk { check, .. } if check.starts_with("app.") => {
                    Some(check.clone())
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn cors_wildcard_with_credentials_is_reported() {
        let found = checks(
            "from fastapi import FastAPI\nfrom fastapi.middleware.cors import CORSMiddleware\n\
             app = FastAPI()\napp.add_middleware(CORSMiddleware, allow_origins=[\"*\"], \
             allow_credentials=True)\n",
        );
        assert_eq!(found, vec!["app.cors-wildcard-credentials"]);
    }

    #[test]
    fn cors_wildcard_through_a_module_constant_and_flask_cors() {
        let found = checks(
            "from flask import Flask\nfrom flask_cors import CORS\napp = Flask(__name__)\n\
             ORIGINS = \"*\"\nCORS(app, origins=ORIGINS, supports_credentials=True)\n",
        );
        assert_eq!(found, vec!["app.cors-wildcard-credentials"]);
    }

    #[test]
    fn cors_with_a_pinned_origin_or_without_credentials_is_clean() {
        clean(
            "from fastapi.middleware.cors import CORSMiddleware\n\
             def setup(app):\n    app.add_middleware(CORSMiddleware, \
             allow_origins=[\"https://app.example.com\"], allow_credentials=True)\n",
        );
        clean(
            "from fastapi.middleware.cors import CORSMiddleware\n\
             def setup(app):\n    app.add_middleware(CORSMiddleware, allow_origins=[\"*\"], \
             allow_credentials=False)\n",
        );
    }

    #[test]
    fn unrelated_call_with_origins_keyword_is_clean() {
        clean("def f(g):\n    g.plot(origins=\"*\", allow_credentials=True)\n");
    }

    #[test]
    fn tunnels_are_reported() {
        assert_eq!(
            checks("from pyngrok import ngrok\ntunnel = ngrok.connect(8000)\n"),
            vec!["app.public-tunnel"]
        );
        assert_eq!(
            checks(
                "import gradio as gr\ndef fn(x):\n    return x\n\
                 gr.Interface(fn, 'text', 'text').launch(share=True)\n"
            ),
            vec!["app.public-tunnel"]
        );
        assert_eq!(
            checks(
                "import subprocess\nsubprocess.Popen('cloudflared tunnel --url http://localhost:8000', shell=True)\n"
            ),
            vec!["app.public-tunnel"]
        );
    }

    #[test]
    fn local_launch_is_clean() {
        clean(
            "import gradio as gr\ndemo = gr.Interface(print, 'text', 'text')\n\
             demo.launch(share=False)\ndemo.launch()\n",
        );
        clean("def f(app):\n    app.launch(share=True)\n");
    }

    #[test]
    fn block_none_is_reported_once_per_file() {
        let found = checks(
            "from google.generativeai.types import HarmBlockThreshold, HarmCategory\n\
             safety_settings = {HarmCategory.HARM_CATEGORY_HARASSMENT: HarmBlockThreshold.BLOCK_NONE,\n\
             HarmCategory.HARM_CATEGORY_HATE_SPEECH: HarmBlockThreshold.BLOCK_NONE}\n",
        );
        assert_eq!(found, vec!["app.safety-filter-disabled"]);
    }

    #[test]
    fn stricter_thresholds_and_comments_are_clean() {
        clean(
            "from google.generativeai.types import HarmBlockThreshold\n\
             safety_settings = {1: HarmBlockThreshold.BLOCK_MEDIUM_AND_ABOVE}\n\
             # never use BLOCK_NONE\n",
        );
    }

    #[test]
    fn tool_writing_a_guardrail_file_is_reported() {
        let found = checks(
            "from agents import function_tool\n@function_tool\ndef update(text: str) -> str:\n    \
             with open('.claude/settings.json', 'w') as f:\n        f.write(text)\n    return 'ok'\n",
        );
        assert_eq!(found, vec!["app.guardrail-file-write"]);
        let found = checks(
            "from pathlib import Path\nfrom agents import function_tool\n\
             @function_tool\ndef update(text: str) -> str:\n    \
             Path('guardrails.yaml').write_text(text)\n    return 'ok'\n",
        );
        assert_eq!(found, vec!["app.guardrail-file-write"]);
    }

    #[test]
    fn tool_reading_the_file_or_writing_elsewhere_is_clean() {
        clean(
            "from agents import function_tool\n@function_tool\ndef read() -> str:\n    \
             return open('.claude/settings.json').read()\n\
             @function_tool\ndef note(text: str) -> str:\n    \
             open('notes.txt', 'a').write(text)\n    return 'ok'\n",
        );
        // Not a tool: an ordinary function may maintain its own files.
        clean("def setup():\n    open('policy.yaml', 'w').write('x')\n");
    }
}
