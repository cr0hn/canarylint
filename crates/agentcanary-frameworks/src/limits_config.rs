//! Adapter for limit and configuration checks read from one call each: a model request or
//! client with no output-token ceiling or no timeout, a conversation memory that keeps the whole
//! history, a remote MCP endpoint over plain HTTP or with no credentials, an A2A agent card with
//! no security scheme, and a hub prompt pulled with no pinned commit. Each result is a
//! `Fact::FrameworkRisk` read by AGL506, AGL507, AGL605, AGL606 and AGL607.
//!
//! Parameter names were read from the frameworks' sources (cited in each rule's docs): openai
//! 3.66 `_base_client.py` and `resources/chat/completions/completions.py`, langchain-openai 1.8
//! `chat_models/base.py`, langchain-classic 1.1 `chains/conversation/base.py` and `hub.py`,
//! mcp 2.3 `client/sse.py` and `client/streamable_http.py`,
//! langchain-mcp-adapters 0.3 `sessions.py`, openai-agents 0.26 `mcp/server.py`, a2a-sdk 1.4
//! `types/a2a_pb2.pyi` and `compat/v0_3/types.py`.

use agentcanary_core::ir::{Fact, Model};
use agentcanary_core::model::Span;

use crate::recognize::{self, FileContext, Role, SeenCall};
use crate::{Adapter, AdapterInput, MarkMaps};

/// Limit and configuration checks over single calls.
#[derive(Debug)]
pub struct LimitsConfigAdapter;

fn risk(
    file: &FileContext,
    span: Span,
    framework: &str,
    check: &str,
    detail: String,
    model: &mut Model,
) {
    model.facts.push(Fact::FrameworkRisk {
        span,
        source: file.source,
        framework: framework.to_owned(),
        check: check.to_owned(),
        detail,
    });
}

/// True when the call forwards `**kwargs`: any option may be inside, so absence is unknown.
fn has_splat(file: &FileContext, call: &SeenCall) -> bool {
    file.text_of(call.span)
        .is_some_and(|text| text.contains("**"))
}

fn has_any(call: &SeenCall, names: &[&str]) -> bool {
    names.iter().any(|name| call.kwarg_span(name).is_some())
}

/// The class name when `path` is `<module>.<class>` with `module` under `package`.
fn class_in<'p>(path: &'p str, package: &str) -> Option<&'p str> {
    let (module, class) = path.rsplit_once('.')?;
    (module == package || module.starts_with(&format!("{package}."))).then_some(class)
}

/// AGL506: an `OpenAI` request with no output-token ceiling; a `ChatOpenAI` with no ceiling or
/// with no timeout (langchain-openai passes `timeout=None` to the `OpenAI` client, which disables
/// the SDK's 600 s default).
fn model_limits(file: &FileContext, call: &SeenCall, path: &str, model: &mut Model) {
    let missing: Vec<&str> = match path {
        "openai.OpenAI.chat.completions.create" => {
            if has_any(call, &["max_tokens", "max_completion_tokens"]) {
                return;
            }
            vec!["`max_completion_tokens`"]
        }
        "openai.OpenAI.responses.create" => {
            if has_any(call, &["max_output_tokens"]) {
                return;
            }
            vec!["`max_output_tokens`"]
        }
        _ => {
            let Some(class) = class_in(path, "langchain_openai") else {
                return;
            };
            if !matches!(class, "ChatOpenAI" | "AzureChatOpenAI") {
                return;
            }
            let mut missing = Vec::new();
            if !has_any(call, &["max_tokens", "max_completion_tokens"]) {
                missing.push("`max_tokens`");
            }
            if !has_any(call, &["timeout", "request_timeout"]) {
                missing.push("`timeout`");
            }
            missing
        }
    };
    if missing.is_empty() || has_splat(file, call) {
        return;
    }
    let detail = format!(
        "model call with no {} and no default ceiling in the SDK",
        missing.join(" and no ")
    );
    risk(
        file,
        call.span,
        "openai",
        "model.unbounded-call",
        detail,
        model,
    );
}

/// AGL507: `LangChain` memory that keeps the whole conversation and sends it on every turn.
fn unbounded_history(file: &FileContext, call: &SeenCall, path: &str, model: &mut Model) {
    let class = class_in(path, "langchain")
        .or_else(|| class_in(path, "langchain_classic"))
        .unwrap_or("");
    let detail = match class {
        "ConversationBufferMemory" => "`ConversationBufferMemory` keeps every message and sends \
                                       the whole history to the model on each turn"
            .to_owned(),
        // `ConversationChain.memory` defaults to `ConversationBufferMemory`.
        "ConversationChain" if !has_any(call, &["memory"]) && !has_splat(file, call) => {
            "`ConversationChain` without `memory` uses `ConversationBufferMemory`, which sends \
             the whole history to the model on each turn"
                .to_owned()
        }
        _ => return,
    };
    risk(
        file,
        call.span,
        "langchain",
        "memory.unbounded-history",
        detail,
        model,
    );
}

/// True when `url` is a literal remote `http://` address (loopback is local transport).
fn plain_http(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let host = rest.split(['/', ':', '?']).next().unwrap_or("");
    !matches!(host, "localhost" | "127.0.0.1" | "0.0.0.0" | "[" | "") && !host.starts_with("127.")
}

fn is_remote_https(url: &str) -> bool {
    url.strip_prefix("https://")
        .map(|rest| rest.split(['/', ':', '?']).next().unwrap_or(""))
        .is_some_and(|host| host != "localhost" && !host.starts_with("127."))
}

/// Report one remote MCP endpoint: `url` is the literal URL, `authed` whether credentials are
/// configured (headers, auth, or a caller-built HTTP client).
fn remote_endpoint(
    file: &FileContext,
    span: Span,
    framework: &str,
    url: &str,
    authed: bool,
    model: &mut Model,
) {
    let detail = if plain_http(url) {
        format!("remote MCP server `{url}` is reached over plain HTTP")
    } else if !authed && is_remote_https(url) {
        format!("remote MCP server `{url}` is reached with no credentials or auth configured")
    } else {
        return;
    };
    risk(file, span, framework, "remote.mcp-insecure", detail, model);
}

const AUTH_KEYS: &[&str] = &["headers", "auth", "httpx_client_factory", "http_client"];

/// AGL605 over a dict of connection options (`params=` of the Agents SDK, one server entry of
/// `MultiServerMCPClient`).
fn endpoint_dict(file: &FileContext, span: Span, framework: &str, model: &mut Model) {
    let Some(entries) = file.dict_of(span) else {
        return;
    };
    let Some(url) = entries
        .iter()
        .find(|(key, _)| key == "url")
        .and_then(|(_, value)| file.literal_text(*value))
    else {
        return;
    };
    let authed = entries
        .iter()
        .any(|(key, _)| AUTH_KEYS.contains(&key.as_str()));
    let spread = file.text_of(span).is_some_and(|text| text.contains("**"));
    if !spread {
        remote_endpoint(file, span, framework, url, authed, model);
    }
}

/// AGL605: remote MCP clients of the MCP SDK, langchain-mcp-adapters and the `OpenAI` Agents SDK.
fn remote_mcp(file: &FileContext, call: &SeenCall, path: &str, model: &mut Model) {
    match path {
        "mcp.client.sse.sse_client"
        | "mcp.client.streamable_http.streamablehttp_client"
        | "mcp.client.streamable_http.streamable_http_client" => {
            let Some(url) = call
                .kwarg_span("url")
                .or_else(|| call.args.first().copied())
                .and_then(|span| file.literal_text(span))
            else {
                return;
            };
            if !has_splat(file, call) {
                let authed = has_any(call, AUTH_KEYS);
                remote_endpoint(file, call.span, "mcp-sdk", url, authed, model);
            }
        }
        _ if class_in(path, "agents.mcp")
            .is_some_and(|class| matches!(class, "MCPServerSse" | "MCPServerStreamableHttp")) =>
        {
            if let Some(params) = call
                .kwarg_span("params")
                .or_else(|| call.args.first().copied())
            {
                endpoint_dict(file, params, "openai-agents", model);
            }
        }
        _ if class_in(path, "langchain_mcp_adapters")
            .is_some_and(|class| class == "MultiServerMCPClient") =>
        {
            let Some(servers) = call
                .kwarg_span("connections")
                .or_else(|| call.args.first().copied())
                .and_then(|span| file.dict_of(span))
            else {
                return;
            };
            for (_, server) in servers {
                endpoint_dict(file, *server, "langchain-mcp-adapters", model);
            }
        }
        _ => {}
    }
}

/// AGL606: an A2A `AgentCard` built with no security scheme and no security requirement.
fn a2a_card(file: &FileContext, call: &SeenCall, path: &str, model: &mut Model) {
    if !matches!(
        path,
        "a2a.types.AgentCard" | "a2a.compat.v0_3.types.AgentCard"
    ) || has_splat(file, call)
        || has_any(
            call,
            &[
                "security_schemes",
                "securitySchemes",
                "security",
                "security_requirements",
            ],
        )
    {
        return;
    }
    let detail = "A2A agent card declares no `security_schemes` or security requirement, so \
                  clients are told the agent needs no authentication"
        .to_owned();
    risk(
        file,
        call.span,
        "a2a",
        "a2a.card-no-security",
        detail,
        model,
    );
}

/// AGL607: a `LangChain` Hub prompt pulled by name with no `:commit` pin.
fn unpinned_prompt(file: &FileContext, call: &SeenCall, path: &str, model: &mut Model) {
    let (framework, name_kw) = match path {
        "langchain.hub.pull" | "langchain_classic.hub.pull" => ("langchain", "owner_repo_commit"),
        _ => return,
    };
    let Some(span) = call
        .kwarg_span(name_kw)
        .or_else(|| call.args.first().copied())
    else {
        return;
    };
    let Some(name) = file.literal_text(span) else {
        return;
    };
    if name.contains(':') {
        return;
    }
    let detail = format!(
        "prompt `{name}` is pulled at its latest commit; any new commit changes the agent's \
         instructions"
    );
    risk(
        file,
        call.span,
        framework,
        "prompt.unpinned-remote",
        detail,
        model,
    );
}

impl Adapter for LimitsConfigAdapter {
    fn id(&self) -> &'static str {
        "limits-config"
    }

    fn mark(
        &self,
        _engine: &mut agentcanary_python::Engine,
        _context: &recognize::Context,
        _marks: &MarkMaps,
    ) {
    }

    fn run(&self, input: &AdapterInput, model: &mut Model) {
        for file in &input.context.files {
            for call in file
                .calls
                .iter()
                .filter(|call| call.role != Role::Decorator && !call.bare)
            {
                let Some(path) = call.effective_path() else {
                    continue;
                };
                model_limits(file, call, path, model);
                unbounded_history(file, call, path, model);
                remote_mcp(file, call, path, model);
                a2a_card(file, call, path, model);
                unpinned_prompt(file, call, path, model);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use agentcanary_core::ir::{Fact, Model};
    use agentcanary_python::Engine;

    use crate::run_all;

    fn checks(code: &str) -> Vec<String> {
        let mut engine = Engine::new();
        engine.add_file("app.py", code);
        let model: Model = run_all(&mut engine, &[]);
        model
            .facts
            .iter()
            .filter_map(|fact| match fact {
                Fact::FrameworkRisk { check, .. } => Some(check.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn openai_request_without_token_ceiling_is_reported() {
        let head = "from openai import OpenAI\nclient = OpenAI()\n";
        let bare = checks(&format!(
            "{head}r = client.chat.completions.create(model='m', messages=[])\n"
        ));
        assert_eq!(bare, ["model.unbounded-call"]);
        let bounded = checks(&format!(
            "{head}r = client.chat.completions.create(model='m', messages=[], max_completion_tokens=500)\n\
             s = client.responses.create(model='m', input='x', max_output_tokens=200)\n"
        ));
        assert!(bounded.is_empty(), "{bounded:?}");
        let spread = checks(&format!(
            "{head}def f(**kw):\n    return client.chat.completions.create(model='m', messages=[], **kw)\n"
        ));
        assert!(spread.is_empty(), "{spread:?}");
    }

    #[test]
    fn chat_openai_needs_tokens_and_timeout() {
        let head = "from langchain_openai import ChatOpenAI\n";
        assert_eq!(
            checks(&format!(
                "{head}llm = ChatOpenAI(model='gpt-4o', max_tokens=100)\n"
            )),
            ["model.unbounded-call"]
        );
        let ok = checks(&format!(
            "{head}llm = ChatOpenAI(model='gpt-4o', max_tokens=100, timeout=30)\n"
        ));
        assert!(ok.is_empty(), "{ok:?}");
    }

    #[test]
    fn buffer_memory_is_reported_and_window_memory_is_not() {
        let buffer = checks(
            "from langchain.memory import ConversationBufferMemory\nm = ConversationBufferMemory()\n",
        );
        assert_eq!(buffer, ["memory.unbounded-history"]);
        let window = checks(
            "from langchain.memory import ConversationBufferWindowMemory\nm = ConversationBufferWindowMemory(k=5)\n",
        );
        assert!(window.is_empty(), "{window:?}");
    }

    #[test]
    fn remote_mcp_over_http_or_without_auth_is_reported() {
        let head = "from mcp.client.streamable_http import streamablehttp_client\n";
        let plain = checks(&format!(
            "{head}c = streamablehttp_client('http://mcp.example.com/mcp', headers={{'A': 'b'}})\n"
        ));
        assert_eq!(plain, ["remote.mcp-insecure"]);
        let open = checks(&format!(
            "{head}c = streamablehttp_client('https://mcp.example.com/mcp')\n"
        ));
        assert_eq!(open, ["remote.mcp-insecure"]);
        let local = checks(&format!(
            "{head}c = streamablehttp_client('http://localhost:8000/mcp')\n"
        ));
        assert!(local.is_empty(), "{local:?}");
        let authed = checks(&format!(
            "{head}c = streamablehttp_client('https://mcp.example.com/mcp', headers={{'Authorization': tok}})\n"
        ));
        assert!(authed.is_empty(), "{authed:?}");
        let adapters = checks(
            "from langchain_mcp_adapters.client import MultiServerMCPClient\n\
             c = MultiServerMCPClient({'a': {'url': 'http://tools.example.com/mcp', 'transport': 'streamable_http'}})\n",
        );
        assert_eq!(adapters, ["remote.mcp-insecure"]);
    }

    #[test]
    fn a2a_card_without_security_is_reported() {
        let head = "from a2a.types import AgentCard\n";
        assert_eq!(
            checks(&format!(
                "{head}card = AgentCard(name='a', url='https://a')\n"
            )),
            ["a2a.card-no-security"]
        );
        let secured = checks(&format!(
            "{head}card = AgentCard(name='a', security_schemes={{'b': s}}, security=[{{'b': []}}])\n"
        ));
        assert!(secured.is_empty(), "{secured:?}");
    }

    #[test]
    fn hub_pull_without_commit_is_reported() {
        let head = "from langchain import hub\n";
        assert_eq!(
            checks(&format!("{head}p = hub.pull('hwchase17/react')\n")),
            ["prompt.unpinned-remote"]
        );
        let pinned = checks(&format!("{head}p = hub.pull('hwchase17/react:d15fe3c4')\n"));
        assert!(pinned.is_empty(), "{pinned:?}");
    }
}
