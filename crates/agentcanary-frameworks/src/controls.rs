//! Adapter for three narrow structural checks that no single framework owns: shared persistent
//! chat memory, an inbound bearer token forwarded to another service, and sub-agents the model
//! defines. Each result is a `Fact::FrameworkRisk` read by AGL205, AGL206 and AGL417.
//!
//! The ideas come from `AutonomyProof` (Apache-2.0, rules AG011, AG014 and AG016); the detection is
//! rebuilt on this engine's origins (`HttpInput`, `ModelOutput`), tool entities and constructor
//! recognition instead of name heuristics.

use agentcanary_core::ir::{Fact, LoopBound, Model, Origin, Sink};
use agentcanary_core::model::Span;

use crate::recognize::{self, FileContext, Role, SeenCall, Tag};
use crate::{Adapter, AdapterInput, MarkMaps};

/// Chat-message-history stores that persist a conversation under one `session_id` key.
const HISTORY_CLASSES: &[&str] = &[
    "RedisChatMessageHistory",
    "SQLChatMessageHistory",
    "MongoDBChatMessageHistory",
    "UpstashRedisChatMessageHistory",
    "PostgresChatMessageHistory",
    "DynamoDBChatMessageHistory",
    "CassandraChatMessageHistory",
    "ElasticsearchChatMessageHistory",
    "FirestoreChatMessageHistory",
    "CosmosDBChatMessageHistory",
];

/// The subset whose first positional parameter is the `session_id`.
const SESSION_FIRST: &[&str] = &[
    "RedisChatMessageHistory",
    "SQLChatMessageHistory",
    "MongoDBChatMessageHistory",
    "UpstashRedisChatMessageHistory",
];

/// Constructors that create an agent.
const AGENT_TAGS: &[Tag] = &[
    Tag::AgentsAgent,
    Tag::PydanticAgent,
    Tag::LangchainAgent,
    Tag::CrewAgent,
    Tag::AutogenAgent,
];

/// Checks over memory, forwarded tokens and agent creation.
#[derive(Debug)]
pub struct ControlsAdapter;

fn risk(
    file: &FileContext,
    call: &SeenCall,
    framework: &str,
    check: &str,
    detail: String,
    model: &mut Model,
) {
    model.facts.push(Fact::FrameworkRisk {
        span: call.span,
        source: file.source,
        framework: framework.to_owned(),
        check: check.to_owned(),
        detail,
    });
}

/// `RedisChatMessageHistory("shared")`: every user's conversation lands under one constant key.
fn constant_session(file: &FileContext, call: &SeenCall, model: &mut Model) {
    let Some(path) = call.effective_path() else {
        return;
    };
    let (module, class) = path.rsplit_once('.').unwrap_or(("", path));
    if !module.starts_with("langchain") || !HISTORY_CLASSES.contains(&class) {
        return;
    }
    let key = call.kwarg_span("session_id").or_else(|| {
        call.args
            .first()
            .copied()
            .filter(|_| SESSION_FIRST.contains(&class))
    });
    if let Some(span) = key
        && file.literal_text(span).is_some()
    {
        let detail = format!(
            "{class} keyed by the constant session id {}",
            file.text_of(span).unwrap_or("")
        );
        risk(
            file,
            call,
            "langchain",
            "memory.constant-session",
            detail,
            model,
        );
    }
}

/// An outbound request whose `Authorization` header (or the whole inbound header set) comes from
/// the request the app received.
fn token_forwarded(input: &AdapterInput, file: &FileContext, call: &SeenCall, model: &mut Model) {
    let Some(info) = input.calls.get(&(file.source, call.span)) else {
        return;
    };
    if info.sink != Some(Sink::Network) {
        return;
    }
    let Some(headers) = info
        .arguments
        .iter()
        .find(|arg| arg.name.as_deref() == Some("headers") && arg.origins.has(Origin::HttpInput))
    else {
        return;
    };
    let forwards = match file.dict_of(headers.span) {
        Some(entries) => entries.iter().any(|(key, value)| {
            key.to_ascii_lowercase().contains("authorization")
                && file.literal_text(*value).is_none()
                && reads_inbound_auth(file, *value)
        }),
        None => file
            .text_of(headers.span)
            .is_some_and(|text| text.contains(".headers")),
    };
    if forwards {
        let detail =
            "an Authorization header received by this app is sent on to another service".to_owned();
        risk(file, call, "web", "network.token-forwarded", detail, model);
    }
}

/// True when an `Authorization` value comes from the inbound request: its text reads headers or an
/// authorization value, or a name in it is assigned from one. Another HTTP-input entry in the same
/// header dict (a tenant id) or a user-submitted token in the body is not the caller's token.
fn reads_inbound_auth(file: &FileContext, value: Span) -> bool {
    let Some(text) = file.text_of(value) else {
        return false;
    };
    let inbound = |t: &str| {
        let t = t.to_ascii_lowercase();
        t.contains("header") || t.contains("authoriz")
    };
    if inbound(text) {
        return true;
    }
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|name| !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()))
        .any(|name| {
            file.text.lines().any(|line| {
                line.trim_start()
                    .strip_prefix(name)
                    .and_then(|rest| rest.trim_start().strip_prefix('='))
                    .is_some_and(|rhs| !rhs.starts_with('=') && inbound(rhs))
            })
        })
}

fn encloses(outer: Span, inner: Span) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

/// An agent constructed from model-chosen values, inside a tool with no approval or in an
/// unbounded loop.
fn model_defined_subagent(
    input: &AdapterInput,
    file: &FileContext,
    call: &SeenCall,
    model: &mut Model,
) {
    if !call
        .effective_path()
        .and_then(recognize::ctor_tag)
        .is_some_and(|tag| AGENT_TAGS.contains(&tag))
    {
        return;
    }
    let Some(info) = input.calls.get(&(file.source, call.span)) else {
        return;
    };
    if !info
        .arguments
        .iter()
        .any(|arg| arg.origins.has(Origin::ModelOutput))
    {
        return;
    }
    let in_open_tool = model.tools.iter().any(|tool| {
        tool.approval.is_none()
            && tool
                .function
                .as_ref()
                .is_some_and(|f| f.source == file.source && encloses(f.span, call.span))
    });
    if in_open_tool || info.in_loop == LoopBound::Unbounded {
        let detail =
            "an agent is created from values the model chose, with no approval or limit".to_owned();
        risk(
            file,
            call,
            "agents",
            "agent.model-defined-subagent",
            detail,
            model,
        );
    }
}

impl Adapter for ControlsAdapter {
    fn id(&self) -> &'static str {
        "controls"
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
                .filter(|call| call.role != Role::Decorator)
            {
                constant_session(file, call, model);
                token_forwarded(input, file, call, model);
                model_defined_subagent(input, file, call, model);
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
    fn constant_session_id_is_reported_and_a_per_user_one_is_not() {
        let head =
            "from langchain_community.chat_message_histories import RedisChatMessageHistory\n";
        let shared = checks(&format!(
            "{head}h = RedisChatMessageHistory('shared', url='redis://x')\n"
        ));
        assert_eq!(shared, ["memory.constant-session"]);
        let kw = checks(&format!(
            "{head}h = RedisChatMessageHistory(session_id='all')\n"
        ));
        assert_eq!(kw, ["memory.constant-session"]);
        let per_user = checks(&format!(
            "{head}def f(uid):\n    return RedisChatMessageHistory(f'u-{{uid}}')\n"
        ));
        assert!(per_user.is_empty(), "{per_user:?}");
    }

    const ROUTE: &str = "import requests\nfrom fastapi import FastAPI, Request\napp = FastAPI()\n";

    #[test]
    fn inbound_authorization_forwarded_is_reported() {
        let code = format!(
            "{ROUTE}@app.post('/x')\ndef x(request: Request):\n    token = request.headers.get('authorization')\n    \
             return requests.get('http://svc/api', headers={{'Authorization': token}})\n"
        );
        assert_eq!(checks(&code), ["network.token-forwarded"]);
    }

    #[test]
    fn service_own_credential_is_not_a_forwarded_token() {
        let code = format!(
            "{ROUTE}@app.post('/x')\ndef x(request: Request):\n    return requests.get('http://svc/api', headers={{'Authorization': 'Bearer abc'}})\n"
        );
        let found = checks(&code);
        assert!(found.is_empty(), "{found:?}");
        // Another header entry is request input (a tenant id) and the token is the service's own.
        let tenant = format!(
            "{ROUTE}@app.post('/x')\ndef x(tenant_id: str):\n    token = load_service_token()\n    \
             return requests.get('http://svc/api', headers={{'Authorization': f'Bearer {{token}}', 'X-Tenant': tenant_id}})\n"
        );
        let found = checks(&tenant);
        assert!(found.is_empty(), "{found:?}");
        let helper = "import requests\ndef call(token):\n    return requests.get('http://svc', headers={'Authorization': token})\n";
        assert!(
            checks(helper).is_empty(),
            "not a route handler: no inbound token"
        );
    }

    #[test]
    fn tool_building_an_agent_from_model_values_is_reported() {
        let head = "from agents import Agent, function_tool\n";
        let open = checks(&format!(
            "{head}@function_tool\ndef spawn(instructions: str):\n    return Agent(name='w', instructions=instructions)\n"
        ));
        assert_eq!(open, ["agent.model-defined-subagent"]);
        let fixed = checks(&format!(
            "{head}@function_tool\ndef spawn(topic: str):\n    return Agent(name='w', instructions='Research one topic')\n"
        ));
        assert!(fixed.is_empty(), "{fixed:?}");
    }
}
