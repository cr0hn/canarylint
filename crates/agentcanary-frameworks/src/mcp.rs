//! Adapter for the MCP ecosystem: the official Python SDK (`mcp`) and
//! `FastMCP` (`fastmcp`), plus JSON configuration files.
//!
//! Verified against `docs/frameworks/research-mcp.md` (python-sdk v2.3.0,
//! fastmcp v4.2.7): SDK v2 removed `mcp.server.fastmcp.FastMCP` (its shim
//! raises on any import), so the recognized server classes are
//! `mcp.server.mcpserver.MCPServer` (SDK) and `fastmcp.FastMCP` (`FastMCP`).
//! Tool declaration is `@server.tool()` (bare decorator on SDK raises) and
//! `@mcp.tool` (bare or called on `FastMCP`); parameters come from the
//! function's annotations and are schema-constrained in both. Transports:
//! `server.run(transport=...)` and `client = fastmcp.Client(transport)`;
//! TLS verification disabling is `verify=False` on `FastMCP` client
//! constructors/transports only (SDK v2 has no `verify` parameter).
//! Configuration files carry `mcpServers` entries with `command`/`args`
//! (stdio) or `url` (remote).
//!
//! Every constant below matches the research notes; anything else is not
//! recognized.

use agentcanary_core::ir::{CoverageNote, Fact, McpServer, Model};
use agentcanary_core::model::Span;
use agentcanary_python::Engine;

use crate::recognize::{self, FileContext, Role, SeenCall};
use crate::{Adapter, AdapterInput, ConfigInput};

/// Adapter id.
#[derive(Debug)]
pub struct McpAdapter;

/// Canonical effective roots.
const SDK_SERVER: &str = "mcp.server.mcpserver.MCPServer";
const FASTMCP_SERVER: &str = "fastmcp.FastMCP";
/// Import paths that construct the same `FastMCP` server class (SDK v1 and the
/// standalone package's re-exports).
const FASTMCP_SERVER_PATHS: [&str; 5] = [
    FASTMCP_SERVER,
    "mcp.server.fastmcp.FastMCP",
    "mcp.server.fastmcp.server.FastMCP",
    "fastmcp.server.FastMCP",
    "fastmcp.server.server.FastMCP",
];
/// The lowlevel server: decorators in mcp 1.x, constructor handlers in mcp 2.x.
const LOWLEVEL_SERVER: &str = "mcp.server.lowlevel.Server";
const LOWLEVEL_DECORATORS: [&str; 3] = ["call_tool", "read_resource", "get_prompt"];
const LOWLEVEL_HANDLER_KWARGS: [&str; 3] = ["on_call_tool", "on_read_resource", "on_get_prompt"];
const FASTMCP_CLIENT: &str = "fastmcp.Client";
const FASTMCP_HTTP: &str = "fastmcp.client.transports.StreamableHttpTransport";
const FASTMCP_SSE: &str = "fastmcp.client.transports.SSETransport";
/// Verified SDK stdio parameters: `from mcp.client.stdio import
/// StdioServerParameters` (dataclass with `command: str`, `args:
/// list[str] = []`; section 3.3). The `Client` constructor accepts it as
/// its server configuration, so a construction is one MCP server
/// declaration whose process the application starts.
const SDK_STDIO_PARAMS: &str = "mcp.client.stdio.StdioServerParameters";
/// Verified SDK transport literals.
const TRANSPORTS: [&str; 3] = ["stdio", "sse", "streamable-http"];
/// Verified `FastMCP` transport literals (`sse`/`streamable-http` are legacy
/// aliases of the modern `http`).
const FASTMCP_TRANSPORTS: [&str; 4] = ["stdio", "http", "sse", "streamable-http"];

impl Adapter for McpAdapter {
    fn id(&self) -> &'static str {
        "mcp"
    }

    fn mark(&self, engine: &mut Engine, context: &recognize::Context, marks: &crate::MarkMaps) {
        // The client chooses what reaches a server function: tool arguments
        // (the model), resource URI-template parameters and prompt arguments
        // (the client or its user). All are untrusted input, like an
        // `@function_tool` parameter, so each decorated function is marked.
        for file in &context.files {
            for call in &file.calls {
                let Some(effective) = call.effective_path() else {
                    continue;
                };
                if call.role == Role::Decorator
                    && let Some(def_span) = call.function_span
                    && [SDK_SERVER, FASTMCP_SERVER].iter().any(|root| {
                        ["tool", "resource", "prompt"]
                            .iter()
                            .any(|kind| effective == format!("{root}.{kind}"))
                    })
                {
                    marks.mark_tool_function(engine, file.source, def_span);
                }
                // Lowlevel handlers receive the raw `arguments` / `uri`.
                if call.role == Role::Decorator
                    && let Some(def_span) = call.function_span
                    && LOWLEVEL_DECORATORS
                        .iter()
                        .any(|kind| effective == format!("{LOWLEVEL_SERVER}.{kind}"))
                {
                    marks.mark_tool_function(engine, file.source, def_span);
                }
                // mcp 2.x: `Server(on_call_tool=handler, ...)` names a function.
                if effective == LOWLEVEL_SERVER {
                    for kwarg in LOWLEVEL_HANDLER_KWARGS {
                        let Some(name) = call.kwarg_text(file, kwarg) else {
                            continue;
                        };
                        if let Some(function) = engine
                            .functions()
                            .iter()
                            .find(|f| f.source == file.source && f.name == name.trim())
                        {
                            marks.mark_tool_function(engine, file.source, function.span);
                        }
                    }
                }
            }
        }
    }

    fn run(&self, input: &AdapterInput, model: &mut Model) {
        for file in &input.context.files {
            for call in &file.calls {
                let Some(effective) = call.effective_path() else {
                    continue;
                };
                match call.role {
                    // A tool an MCP server defines is not an agent tool: MCP server code is
                    // out of scope (owner, 2026-12-09); the agent side (clients, launched
                    // servers, remote servers) is modelled below.
                    Role::Decorator if is_tool_decorator(effective, call, file) => {}
                    // A bare decorator on the SDK root raises at runtime
                    // (`@server.tool` must be called); recognized but not
                    // modeled, so only a coverage note.
                    Role::Decorator if is_bare_sdk_tool(effective, call) => {
                        model.coverage.push(CoverageNote {
                            source: file.source,
                            span: Some(call.span),
                            framework: Some("mcp".to_owned()),
                            message: "unsupported construct: bare @server.tool decorator on the official SDK server; it must be called (@server.tool()) and is not modeled.".to_owned(),
                        });
                    }
                    Role::Decorator => {}
                    Role::Plain | Role::BareExpr => {
                        Self::plain_call(file, call, effective, input, model);
                    }
                }
            }
        }
        Self::config_servers(input, model);
    }
}

fn is_tool_decorator(effective: &str, call: &SeenCall, file: &FileContext) -> bool {
    // FastMCP `@mcp.tool` / `@mcp.tool(...)`: bare or called on a bound
    // FastMCP root. Bare SDK decorators raise at runtime and stay
    // unrecognized; they would classify as `mcp.server.mcpserver.MCPServer.tool`
    // exactly like the called form, so the bare form on the SDK root is
    // treated as a coverage note instead.
    let is_bound_tool =
        effective == format!("{SDK_SERVER}.tool") || effective == format!("{FASTMCP_SERVER}.tool");
    if !is_bound_tool {
        return false;
    }
    if call.bare {
        // FastMCP allows the bare form, the SDK does not.
        server_root(call, file) == FASTMCP_SERVER
    } else {
        true
    }
}

/// True when a bare decorator names the SDK server's tool method: the form
/// that raises `TypeError` at runtime in the official SDK v2.
fn is_bare_sdk_tool(effective: &str, call: &SeenCall) -> bool {
    call.bare && effective == format!("{SDK_SERVER}.tool")
}

/// The canonical root a decorator call's root binds to.
fn server_root(call: &SeenCall, _file: &FileContext) -> &'static str {
    let Some(effective) = call.effective_path() else {
        return "";
    };
    if effective.starts_with(SDK_SERVER) {
        SDK_SERVER
    } else if effective.starts_with(FASTMCP_SERVER) {
        FASTMCP_SERVER
    } else {
        ""
    }
}

impl McpAdapter {
    /// Plain calls: server or client construction, transport runs.
    #[allow(clippy::too_many_lines)]
    fn plain_call(
        file: &FileContext,
        call: &SeenCall,
        effective: &str,
        input: &AdapterInput,
        model: &mut Model,
    ) {
        if effective == SDK_SERVER || FASTMCP_SERVER_PATHS.contains(&effective) {
            Self::server_construction(file, call, effective, input, model);
            return;
        }
        if effective == FASTMCP_CLIENT || effective == FASTMCP_HTTP || effective == FASTMCP_SSE {
            Self::client_construction(file, call, effective, model);
            return;
        }
        // `StdioServerParameters(command=..., args=...)`: the SDK's
        // verified stdio server configuration object (section 3.3). It
        // declares the process the MCP client would start.
        if let Some((kind, detail)) = unsafe_config(file, call, effective) {
            push_unsafe(file, call, kind, detail, model);
        }
        if effective == SDK_STDIO_PARAMS {
            Self::stdio_params(file, call, model);
            return;
        }

        // `server.run(transport=...)`: the transport fact rides on the
        // server; a model-request surface does not exist in MCP. The run
        // in a loop is not a model invocation — record a coverage note
        // when a transport run appears inside an unbounded loop, since the
        // rules read loop context of model invocations only.
        let is_run = effective == format!("{SDK_SERVER}.run")
            || effective == format!("{FASTMCP_SERVER}.run");
        if is_run {
            Self::transport_run(file, call, input, model);
        }
    }

    /// Server construction: entity with transport (from a `run(transport=)`
    /// call elsewhere in the file, when statically attributable) and the
    /// `FastMCP` TLS story. TLS disabling lives on clients, not servers, so
    /// `tls_verify_disabled` is set only from client facts.
    fn server_construction(
        file: &FileContext,
        call: &SeenCall,
        effective: &str,
        input: &AdapterInput,
        model: &mut Model,
    ) {
        let framework = if effective == SDK_SERVER {
            "mcp-sdk"
        } else {
            "fastmcp"
        };
        // Name: `name=` keyword, else the first positional string literal
        // (`MCPServer('demo')`).
        let _name = call
            .kwarg_span("name")
            .and_then(|span| file.literal_text(span).map(str::to_owned))
            .or_else(|| {
                input
                    .calls
                    .get(&(file.source, call.span))
                    .and_then(|facts| facts.arguments.first())
                    .filter(|argument| argument.name.is_none())
                    .and_then(|argument| argument.value_text.clone())
            });
        model.mcp_servers.push(McpServer {
            span: call.span,
            source: file.source,
            framework: framework.to_owned(),
            transport: None,
            executable: None,
            tls_verify_disabled: false,
        });
        let _ = file;
    }

    /// `StdioServerParameters(command=..., args=...)`: one stdio server
    /// declaration. The first `command` string literal is the process the
    /// client starts; a non-literal `command` stays statically unknown
    /// and produces a server with no executable. The `Client`
    /// constructor accepts this object as its server argument (section
    /// 3.3), so the declaration itself carries the server fact.
    fn stdio_params(file: &FileContext, call: &SeenCall, model: &mut Model) {
        let executable = call
            .kwarg_span("command")
            .and_then(|span| file.literal_text(span).map(str::to_owned));
        model.mcp_servers.push(McpServer {
            span: call.span,
            source: file.source,
            framework: "mcp-sdk".to_owned(),
            transport: Some("stdio".to_owned()),
            executable,
            tls_verify_disabled: false,
        });
    }

    /// `FastMCP` client or transport construction: TLS verification
    /// disabled only on an explicit `verify=False`.
    fn client_construction(
        file: &FileContext,
        call: &SeenCall,
        effective: &str,
        model: &mut Model,
    ) {
        let tls_disabled = call
            .kwarg_span("verify")
            .is_some_and(|span| file.text_of(span) == Some("False"));
        // FastMCP transports run servers as subprocesses: the executable
        // is `command=` on stdio transports.
        let executable = call
            .kwarg_span("command")
            .and_then(|span| file.literal_text(span).map(str::to_owned));
        model.mcp_servers.push(McpServer {
            span: call.span,
            source: file.source,
            framework: "fastmcp".to_owned(),
            transport: Some(transport_of(effective).to_owned()),
            executable,
            tls_verify_disabled: tls_disabled,
        });
        if tls_disabled {
            model.facts.push(Fact::TlsVerificationDisabled {
                span: call.span,
                source: file.source,
                client: effective.to_owned(),
            });
        }
    }

    /// `server.run(transport=...)`: the transport; the run is not a model
    /// request, so no `ModelInvocation` is added, but an explicitly absent
    /// transport means the default (`stdio` for both SDKs).
    fn transport_run(file: &FileContext, call: &SeenCall, input: &AdapterInput, model: &mut Model) {
        let transport = call.kwarg_span("transport").map(|span| {
            file.literal_text(span)
                .unwrap_or_default()
                .trim()
                .trim_matches(|q| q == '\'' || q == '"')
                .to_owned()
        });
        let Some(value) = transport.as_deref() else {
            // No explicit argument: the `stdio` default in both SDKs; an
            // absent argument alone is never a fact.
            return;
        };
        let valid = TRANSPORTS.contains(&value) || FASTMCP_TRANSPORTS.contains(&value);
        let _ = input;
        if valid {
            // Update the bound server's transport: find the McpServer
            // record whose root the call's root binds to, by span
            // matching through bindings.
            Self::apply_transport(model, file, call, value);
        } else {
            model.coverage.push(agentcanary_core::ir::CoverageNote {
                source: file.source,
                span: Some(call.span),
                framework: Some("mcp".to_owned()),
                message: "unsupported construct: unrecognized transport literals on server.run."
                    .to_owned(),
            });
        }
    }

    /// Attaches the transport to the server entity whose root the run
    /// call's root is bound to.
    fn apply_transport(model: &mut Model, file: &FileContext, call: &SeenCall, transport: &str) {
        let Some(root) = call.path.as_deref().and_then(|path| path.split('.').next()) else {
            return;
        };
        // Find the binding's constructor span, and the server record with
        // that span; the binding map is position-aware by construction.
        let Some(effective) = call.effective_path() else {
            return;
        };
        let server_framework = if effective.starts_with(SDK_SERVER) {
            "mcp-sdk"
        } else {
            "fastmcp"
        };
        let Some(value_span) = file.ctor_value_span_at(root, call.span.start) else {
            return;
        };
        for server in &mut model.mcp_servers {
            if server.span == value_span && server.framework == server_framework {
                server.transport = Some(transport.to_owned());
            }
        }
    }

    /// JSON configuration files: `mcpServers` entries produce `McpServer`
    /// facts. They carry no `SourceId`, so the fact uses source zero and a
    /// span covering the whole file text (documented limitation).
    fn config_servers(input: &AdapterInput, model: &mut Model) {
        for config in input.config {
            let Some(value) = parse_json(config) else {
                continue;
            };
            let Some(servers) = value.get("mcpServers").and_then(|v| v.as_object()) else {
                continue;
            };
            let span = Span::new(0, config.text.len());
            for (name, entry) in servers {
                let command = entry
                    .get("command")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned);
                let url = entry.get("url").and_then(|v| v.as_str());
                let transport = entry
                    .get("transport")
                    .or_else(|| entry.get("type"))
                    .and_then(|v| v.as_str())
                    .map_or_else(
                        || {
                            if command.is_some() {
                                "stdio".to_owned()
                            } else {
                                String::new()
                            }
                        },
                        str::to_owned,
                    );
                let tls_disabled = entry
                    .get("verify")
                    .is_some_and(|v| v == &serde_json::Value::Bool(false));
                model.mcp_servers.push(McpServer {
                    span,
                    source: agentcanary_core::model::SourceId(0),
                    framework: format!("mcp-config:{name}"),
                    transport: non_empty(transport),
                    executable: command.or_else(|| url.map(str::to_owned)),
                    tls_verify_disabled: tls_disabled,
                });
            }
        }
    }
}

/// `StdioServerParameters(env=<whole os.environ>)`: `(kind, detail)`.
fn unsafe_config(
    file: &FileContext,
    call: &SeenCall,
    effective: &str,
) -> Option<(&'static str, String)> {
    if effective == SDK_STDIO_PARAMS
        && let Some(env) = call.kwarg_text(file, "env")
    {
        let env = env.trim();
        if env == "os.environ"
            || ["**os.environ", "dict(os.environ", "os.environ.copy()"]
                .iter()
                .any(|needle| env.contains(needle))
        {
            return Some((
                "env-leak",
                "the spawned MCP server inherits the whole process environment".to_owned(),
            ));
        }
    }
    None
}

fn push_unsafe(file: &FileContext, call: &SeenCall, kind: &str, detail: String, model: &mut Model) {
    model.facts.push(Fact::McpUnsafeConfig {
        span: call.span,
        source: file.source,
        kind: kind.to_owned(),
        detail,
    });
}

fn transport_of(effective: &str) -> &'static str {
    match effective {
        FASTMCP_HTTP => "http",
        FASTMCP_SSE => "sse",
        _ => "stdio",
    }
}

/// Parses one configuration input as JSON.
fn parse_json(config: &ConfigInput) -> Option<serde_json::Value> {
    serde_json::from_str(&config.text).ok()
}

/// `Some(value)` only when `value` is non-empty.
fn non_empty(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use agentcanary_core::ir::Fact;
    use agentcanary_python::Engine;

    use crate::{ConfigInput, run_all};

    fn analyze(code: &str) -> agentcanary_core::ir::Model {
        let mut engine = Engine::new();
        engine.add_file("test.py", code);
        run_all(&mut engine, &[])
    }

    #[test]
    fn aliased_sdk_server_constructor_is_recognized() {
        let model =
            analyze("from mcp.server.mcpserver import MCPServer as Server\nsrv = Server('demo')\n");
        assert_eq!(model.mcp_servers.len(), 1, "{:?}", model.mcp_servers);
        assert_eq!(model.mcp_servers[0].framework, "mcp-sdk");
    }

    #[test]
    fn fastmcp_server_constructor_is_recognized() {
        let model = analyze("from fastmcp import FastMCP\nmcp = FastMCP('demo')\n");
        assert_eq!(model.mcp_servers.len(), 1, "{:?}", model.mcp_servers);
        assert_eq!(model.mcp_servers[0].framework, "fastmcp");
    }

    const SHADOWED_SERVER: &str =
        "from mcp.server.mcpserver import MCPServer\nMCPServer = {}\nsrv = MCPServer('x')\n";

    #[test]
    fn sdk_v1_fastmcp_constructor_registers_server_not_its_tool() {
        let model = analyze(
            "from mcp.server.fastmcp import FastMCP\nmcp = FastMCP('demo')\n\n@mcp.tool()\ndef f(x: str) -> str:\n    return x\n",
        );
        assert_eq!(model.mcp_servers.len(), 1, "{:?}", model.mcp_servers);
        // MCP server code is out of scope (owner, 2026-12-09): its tools are not agent tools.
        assert!(model.tools.is_empty(), "{:?}", model.tools);
    }

    #[test]
    fn shadowed_import_is_not_recognized() {
        let model = analyze(SHADOWED_SERVER);
        assert!(model.mcp_servers.is_empty(), "{:?}", model.mcp_servers);
    }

    #[test]
    fn sdk_tool_decorator_is_not_an_agent_tool() {
        let code = "\
from mcp.server.mcpserver import MCPServer

server = MCPServer('demo')

@server.tool()
def read_file(path: str) -> str:
    import os
    os.remove(path)
    return 'ok'
";
        let model = analyze(code);
        assert!(model.tools.is_empty(), "MCP server tool: {:?}", model.tools);
    }

    #[test]
    fn bare_sdk_tool_decorator_is_unmodeled_without_entity() {
        let code = "\
from mcp.server.mcpserver import MCPServer

server = MCPServer('demo')

@server.tool
def read_file(path: str) -> str:
    return path
";
        let model = analyze(code);
        assert!(
            model.tools.is_empty(),
            "bare SDK decorator raises at runtime: {:?}",
            model.tools
        );
        assert!(
            model
                .coverage
                .iter()
                .any(|note| note.framework.as_deref() == Some("mcp")),
            "coverage note: {:?}",
            model.coverage
        );
    }

    #[test]
    fn fastmcp_verify_false_emits_tls_fact() {
        let code = "\nfrom fastmcp import Client\nclient = Client('http://example.com/mcp', verify=False)\n";
        let model = analyze(code);
        assert!(
            model
                .facts
                .iter()
                .any(|fact| matches!(fact, Fact::TlsVerificationDisabled { .. })),
            "tls fact: {:?}",
            model.facts
        );
        assert!(
            model
                .mcp_servers
                .iter()
                .any(|server| server.tls_verify_disabled)
        );
    }

    #[test]
    fn fastmcp_client_without_verify_argument_emits_no_tls_fact() {
        let code = "from fastmcp import Client\nclient = Client('http://example.com/mcp')\n";
        let model = analyze(code);
        assert!(
            model
                .facts
                .iter()
                .all(|fact| !matches!(fact, Fact::TlsVerificationDisabled { .. })),
            "absent argument is never a fact: {:?}",
            model.facts
        );
    }

    #[test]
    fn config_file_mcp_servers_are_recognized() {
        let mut engine = Engine::new();
        engine.add_file("test.py", "");
        let config = [ConfigInput::new(
            ".mcp.json",
            r#"{ "mcpServers": { "fs": { "command": "npx", "args": ["-y", "@model/filesystem"] } } }"#,
        )];
        let model = run_all(&mut engine, &config);
        assert_eq!(model.mcp_servers.len(), 1, "{:?}", model.mcp_servers);
        assert_eq!(model.mcp_servers[0].executable.as_deref(), Some("npx"));
        assert_eq!(model.mcp_servers[0].transport, Some("stdio".to_owned()));
    }

    fn unsafe_kinds(model: &agentcanary_core::ir::Model) -> Vec<String> {
        model
            .facts
            .iter()
            .filter_map(|fact| match fact {
                Fact::McpUnsafeConfig { kind, detail, .. } => Some(format!("{kind}: {detail}")),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn mcp_server_http_config_is_out_of_scope() {
        let model = analyze("from fastmcp import FastMCP\nmcp = FastMCP('d')\nmcp.run()\n");
        assert_eq!(unsafe_kinds(&model), Vec::<String>::new());
        let model = analyze(
            "from fastmcp import FastMCP\nmcp = FastMCP('d', auth=provider)\nmcp.run(transport='http')\n",
        );
        assert!(
            unsafe_kinds(&model).is_empty(),
            "{:?}",
            unsafe_kinds(&model)
        );
    }

    #[test]
    fn stdio_env_that_filters_variables_is_not_a_leak() {
        let leak = "import os\nfrom mcp.client.stdio import StdioServerParameters\np = StdioServerParameters(command='x', env=dict(os.environ))\n";
        let safe = "import os\nfrom mcp.client.stdio import StdioServerParameters\np = StdioServerParameters(command='x', env={'PATH': os.environ['PATH']})\n";
        assert_eq!(unsafe_kinds(&analyze(leak)).len(), 1);
        assert_eq!(unsafe_kinds(&analyze(safe)), Vec::<String>::new());
    }

    #[test]
    fn invalid_config_file_is_ignored() {
        let mut engine = Engine::new();
        engine.add_file("test.py", "");
        let config = [ConfigInput::new("broken.json", "{ not json")];
        let model = run_all(&mut engine, &config);
        assert_eq!(
            model.mcp_servers,
            [] as [agentcanary_core::ir::McpServer; 0]
        );
    }

    #[test]
    fn transport_run_updates_server_entity() {
        let code = "from fastmcp import FastMCP\nmcp = FastMCP('x')\nmcp.run(transport='stdio')\n";
        let model = analyze(code);
        let transport = model
            .mcp_servers
            .iter()
            .find(|server| server.framework == "fastmcp")
            .and_then(|server| server.transport.clone());
        assert_eq!(transport.as_deref(), Some("stdio"));
    }

    #[test]
    fn bare_fastmcp_tool_is_not_an_agent_tool() {
        let code = "\
from fastmcp import FastMCP

mcp = FastMCP('x')

@mcp.tool
def report(ctx: Context, city: str) -> str:
    return city
";
        let model = analyze(code);
        assert!(model.tools.is_empty(), "MCP server tool: {:?}", model.tools);
    }

    #[test]
    fn no_model_invocation_is_emitted_for_transport_runs() {
        let code = "from fastmcp import FastMCP\nmcp = FastMCP('x')\nmcp.run(transport='stdio')\n";
        let model = analyze(code);
        assert_eq!(
            model.model_invocations,
            [] as [agentcanary_core::ir::ModelInvocation; 0]
        );
    }
}
