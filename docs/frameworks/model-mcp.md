# Security model: MCP Python SDK (`mcp`) and FastMCP (`fastmcp`), versioned

Scope: static analysis of MCP server and client APPLICATIONS written in Python (their own source), not the libraries.
Method: wheels read with `pip download --no-deps` (never installed), 2026-12-07, plus `docs/migration.md` of
python-sdk v2.3.0. Tags: [V] read in source, [C] from migration guide / docs only, [U] not verified (inferred).
Raw excerpts: the raw excerpts (not published) (file named per section below). Companion: `research-mcp.md`
(constructor and transport shapes), `crates/agentcanary-frameworks/src/mcp.rs` (current adapter).

Wheels read: `mcp` 1.2.0, 1.9.4, 1.10.1, 1.23.0, 1.30.0, 2.0.0 (partial), 2.3.0; `fastmcp` 1.0, 2.0.0, 2.14.7;
`fastmcp-slim` 3.4.13 and 4.2.7 (`fastmcp==3.x/4.x` are 8 KB meta wheels that pin `fastmcp-slim[client,server]`;
the code lives in `fastmcp-slim`, import name stays `fastmcp`).

## 0. Version map

| Package | Era | Server class (import path) | Notes |
|---|---|---|---|
| `mcp` 1.0 - 1.1 | lowlevel only | `mcp.server.Server` | decorators `@server.call_tool()` etc. [U exact: no FastMCP in 1.0/1.1] |
| `mcp` >=1.2, <2 | high-level | `mcp.server.fastmcp.FastMCP` | built in from 1.2.0 [V 1.2.0]; ToolAnnotations from ~1.8 [V 1.9.4, absent in 1.2.0 `tool()`] |
| `mcp` >=2.0 | high-level | `mcp.server.mcpserver.MCPServer` | `FastMCP` renamed; `mcp.server.fastmcp` raises on import [C migration L645; research-mcp.md] |
| `fastmcp` 1.0 | standalone | `fastmcp.FastMCP` | the pre-merge copy of the SDK class [V fastmcp==1.0] |
| `fastmcp` 2.0 - 2.14.x | standalone | `fastmcp.FastMCP` (`fastmcp.server.server.FastMCP`) | own server stack on top of `mcp` 1.x; fastmcp.json, auth providers, proxy, OpenAPI [V 2.14.7] |
| `fastmcp` 3.x | standalone | same path | providers/transforms rewrite, `enabled=`, `include_tags`, `tool_serializer` removed [V 3.4.13] |
| `fastmcp` 4.x | standalone | same path | server-side sampling removed, built on `mcp` 2.x, httpx2 [V 4.2.7] |

Import-path trap: `from mcp.server.fastmcp import FastMCP` (SDK 1.x) and `from fastmcp import FastMCP` (standalone)
are different classes with different decorator signatures (section 1.3). SDK 2 `MCPServer` and standalone
`FastMCP` 4 are different again.

## 1. Tool, resource and prompt definitions; model-controlled parameters

MCP server handlers are called by the MCP client on behalf of the model (tool args) or of the client/user
(resource URI-template params, prompt args). All of them are untrusted input. Evidence:
`mcp-1.x-fastmcp-decorators.md`, `mcp-2.3.0-lowlevel-server.md`, `fastmcp-*-server.md`.

### 1.1 Official SDK high-level

| Qualified path | Versions | Model/client-controlled |
|---|---|---|
| `mcp.server.fastmcp.FastMCP.tool` | mcp 1.2 - 1.30 | every function parameter except one annotated `Context`; schema from annotations. Must be CALLED `@mcp.tool()` [V] |
| `mcp.server.fastmcp.FastMCP.resource(uri)` | mcp 1.2 - 1.30 | `{param}` placeholders in the URI; regex `[^/]+` per param (single segment, no `/`) [V 1.30 templates.py `matches`] |
| `mcp.server.fastmcp.FastMCP.prompt` | mcp 1.2 - 1.30 | all function parameters (client/user supplied) [V] |
| `mcp.server.mcpserver.MCPServer.tool/resource/prompt` | mcp >=2.0 | same; `resource(uri, ..., security=ResourceSecurity)`; RFC 6570 templates (`{+path}`, `{?q}`) [V 2.3.0] |
| `mcp.server.fastmcp.FastMCP.call_tool(name, arguments)` / `MCPServer.call_tool` | 1.x / 2.x | in-process call; `arguments` is model dict [V] |
| `ToolAnnotations(readOnlyHint, destructiveHint, idempotentHint, openWorldHint, title)` via `annotations=` | mcp >=~1.8 | hints only; docstring: "Clients should never make tool use decisions based on ToolAnnotations received from untrusted servers" [V 1.30]. In 2.x fields are snake_case in Python (`read_only_hint`), camelCase on the wire; ctor still accepts camelCase [C migration L287-340] |

Tool function parameters are tainted. A tool annotated `readOnlyHint=True` that writes files or calls a shell
is a lie to the client (flag). `destructiveHint` default is true when unset (spec docstring) [V 1.30].

### 1.2 Official SDK lowlevel

| Qualified path | Versions | Notes |
|---|---|---|
| `mcp.server.lowlevel.Server.call_tool(*, validate_input=True)` decorator | mcp 1.x | handler `(name: str, arguments: dict)`; `validate_input=False` skips JSON-schema validation of model args [V 1.30] |
| `Server.list_tools()`, `read_resource()`, `get_prompt()`, `list_resources()`, `list_prompts()`, `completion()` decorators | mcp 1.x | `read_resource` handler receives `uri: AnyUrl` (client-controlled) [V 1.30] |
| `Server(name, on_call_tool=..., on_read_resource=..., on_get_prompt=..., on_list_tools=...)` | mcp >=2.0 | constructor keyword handlers replace the decorators; `(ctx: ServerRequestContext, params: CallToolRequestParams)`; `params.arguments` is model-controlled [V 2.3.0, C migration L1305]. Decorator form raises in 2.x [C] |
| `Server(get_tool_input_schema=...)` | mcp >=2.0 | hook for input validation of lowlevel tools [V 2.3.0 signature] |

Lowlevel handlers get raw `arguments` / `uri`: no schema or path-safety by construction. 2.x lowlevel tool
handlers do not turn exceptions into `is_error` results [C migration L1492].

### 1.3 Standalone FastMCP

`fastmcp.FastMCP.tool` (bare `@mcp.tool` and called both legal, unlike the SDK) [V 2.14.7, 3.4.13].

| Feature | 1.0 | 2.0 | 2.14 | 3.4 | 4.2 |
|---|---|---|---|---|---|
| `tool(name, description)` only | yes | `name, description, tags` | - | - | - |
| `annotations`, `output_schema`, `meta`, `task`, `title`, `icons` | no | no | yes | yes | yes |
| `exclude_args=[...]` (arg hidden from the model, must have a default) | no | no | yes | yes | not in `server.py` of 4.2.7 [U moved?] |
| `enabled=` | no | no | yes | removed (use `server.enable/disable`) | removed |
| `timeout=`, `auth=`, `run_in_thread=True`, `version=` | no | no | no | yes | yes |

`run_in_thread` default True, `timeout` on a sync function is a silent no-op ("inline calls have no
cancellation checkpoints") [V 4.2.7 function_tool.py:267]. `tool(auth=require_scopes(...))` is a per-component
authorization check (3.x+), but it is skipped on stdio (section 4).

`resource(uri)`: `{param}` single segment, `{param*}` wildcard multi-segment [research-mcp.md]; no path
sanitisation of the extracted value in the version range read [U for 4.x ResourceSecurity: `server.resource(..., security=)`
exists in 4.2.7 per research-mcp.md; defaults not re-read here].

## 2. Sources (return values that are model output or external content)

| Qualified path | Versions | Tag |
|---|---|---|
| `mcp.ClientSession.call_tool(name, arguments)` -> `CallToolResult.content[*].text` / `.structuredContent` | mcp 1.x (`structured_content` snake_case in 2.x) | external content: tool server output. Untrusted when the server is third party |
| `mcp.ClientSession.read_resource(uri)` -> `ReadResourceResult.contents[*].text/blob` | mcp 1.x | external content (files, web) |
| `mcp.ClientSession.get_prompt(name, arguments)` -> `GetPromptResult.messages` | mcp 1.x | external content that is placed in the model context |
| `mcp.Client.call_tool/read_resource/get_prompt` | mcp >=2.0 | same; may return `InputRequiredResult` (multi round trip) [V 2.3.0 client.py:629,756,869] |
| `fastmcp.Client.call_tool(...)` -> `CallToolResult` (`.content`, `.data`, `.structured_content`); `raise_on_error=True` default in 3.x/4.x (2.x `False`) [V 4.2.7 mixins/tools.py:308; 2.x untested [U]] | fastmcp 2 - 4 | external content |
| `fastmcp.Client.read_resource`, `.get_prompt`, `.list_tools` (tool descriptions are injection vectors) | fastmcp 2 - 4 | external content |
| `Context.sample(...)` -> `SamplingResult.text` / `.result` (server asks the CLIENT's model) | fastmcp 2.x, 3.x only | model output [V 2.14.7/3.4.13] |
| `ServerSession.create_message(...)` -> `CreateMessageResult` | mcp 1.x (>=1.2), 2.x deprecated | model output [V 1.2.0, 1.10.1, 2.3.0] |
| `Context.elicit(...)` -> `AcceptedElicitation.data` | mcp >=1.10, fastmcp 2.10+ [U exact], 3.x, 4.x | USER input from the client UI (untrusted for use in sinks) [V 1.10.1, 2.3.0, 4.2.7] |
| `Context.read_resource(uri)` | mcp 1.x/2.x, fastmcp 2.x-4.x | in-process resource read; result is whatever the resource returns |

The unit of taint is the client-side return value: the app that calls a remote MCP server passes untrusted text
to its LLM or to a sink. Server-side, tool args are the sources (section 1).

## 3. Dangerous components shipped by the framework

Evidence: `mcp-2.3.0-resource-security.md`, `mcp-2.3.0-transport-security.md`, `fastmcp-*-server.md`,
`fastmcp-auth-and-client.md`, `mcp-1.x-fastmcp-decorators.md`.

| Component | Versions | Knob and default |
|---|---|---|
| `mcp.server.fastmcp.resources.FileResource(path=...)`, `DirectoryResource(path=...)` | mcp 1.x | reads any absolute path; only check is `path.is_absolute()`. No root confinement [V 1.30 types.py]. If `path` comes from a template param -> arbitrary file read |
| `mcp.server.mcpserver.resources.FileResource` | mcp 2.x | same, plus `encoding`; no root confinement [V 2.3.0] |
| `HttpResource(url=...)` | mcp 1.x, 2.x | `httpx.AsyncClient().get(url)`, no allowlist, redirects per httpx default: SSRF if `url` is attacker controlled [V] |
| Resource templates with path-like params | mcp 1.x | NO traversal check: `file://{path}` with `../` reaches parent dirs. The `[^/]+` regex stops raw `/` but not `..` or percent-encoded `%2F` [V 1.30; U exploitability of `%2F`] |
| `ResourceSecurity(reject_path_traversal=True, reject_absolute_paths=True, reject_null_bytes=True, exempt_params=frozenset())` | mcp >=2.0 | default ON for all templates (`DEFAULT_RESOURCE_SECURITY`); `exempt_params` or `resource_security=ResourceSecurity(reject_path_traversal=False)` opts out [V 2.3.0 templates.py:29-86] |
| `mcp.shared.path_security.safe_join(base, path)`, `contains_path_traversal`, `is_absolute_path` | mcp >=2.0 | the sanctioned sanitizer for fs access [V 2.3.0] |
| HTTP transport without auth: `FastMCP.run(transport="streamable-http"/"sse")`, `.streamable_http_app()`, `.sse_app()` | mcp 1.x, 2.x | `auth=None` -> every route open; `host` default `127.0.0.1`. `host="0.0.0.0"` exposes tools to the network unauthenticated [V] |
| DNS rebinding protection `TransportSecuritySettings(enable_dns_rebinding_protection=True, allowed_hosts=[], allowed_origins=[])` | mcp >=1.10 (class), auto-enabled >=1.23.0 | `TransportSecurityMiddleware` default (no settings) = protection OFF "for backwards compatibility" [V 2.3.0]. FastMCP/MCPServer auto-enable ONLY when `transport_security is None` and host in `127.0.0.1, localhost, ::1`, with `127.0.0.1:*`, `localhost:*`, `[::1]:*`; any other host leaves it OFF unless passed explicitly [V 1.23.0, 1.30.0, 2.3.0; 1.10.1 has no auto-enable]. Absent Origin is accepted; Host wildcard only as `:*` port suffix [V] |
| `TransportSecuritySettings(enable_dns_rebinding_protection=False)` or `allowed_hosts=["*"]`-like lists | mcp >=1.10 | explicit opt-out; `["*"]` is NOT a wildcard in the matcher (exact or `host:*`) [V] |
| `mcp.client.stdio.StdioServerParameters(command, args, env=None, cwd=None)` | mcp 1.x, 2.x | spawns a process: command injection if `command`/`args` come from config or the model. `env=None` -> only `DEFAULT_INHERITED_ENV_VARS` (PATH, HOME, ...) inherited, not secrets [V 1.30]; explicit `env={**os.environ}` leaks secrets |
| `fastmcp.client.transports.StdioTransport/PythonStdioTransport/NpxStdioTransport/UvxStdioTransport(command,...)`, `MCPConfigTransport(config)` | fastmcp 2 - 4 | process spawn from config; `MCPConfig` entries `command/args/env` [research-mcp.md 5.1] |
| `fastmcp.client.transports.StreamableHttpTransport/SSETransport(verify=False)`, `Client(verify=False)` | fastmcp 2 - 4 | TLS verification off [research-mcp.md 4]. SDK 1.x/2.x: only via a custom `httpx` client |
| `FastMCP.from_openapi(spec, client=...)`, `FastMCP.from_fastapi(app)` | fastmcp 2.x, 3.x, 4.x | exposes every HTTP route as a tool; default `RouteMap` maps GET/POST... to tools/resources; `forward_client_headers=True` default in 4.2.7 (forwards the MCP client's Authorization headers to the upstream API) [V 4.2.7]; 2.14 [U] |
| `FastMCP.as_proxy(...)` (2.x, 3.x), `fastmcp.server.create_proxy(target)` (3.x/4.x), `FastMCP.mount(server, prefix)` , `import_server` | fastmcp 2 - 4 | re-exports tools of a remote/ other server; its tool descriptions and results are external content passed to the model. `import_server` removed in 4.x [V 4.2.7: absent] |
| `StaticTokenVerifier(tokens={...})` | fastmcp 2.x - 4.x | docstring: "WARNING: Never use this in production - tokens are stored in plain text" [V 4.2.7] |
| `DebugTokenVerifier(validate=lambda token: True)` | fastmcp 3.x, 4.x [U 2.14: debug.py present] | default accepts any non-empty token [V 4.2.7] |
| `OAuthProxy(..., require_authorization_consent=True, allowed_client_redirect_uris=None)` | fastmcp 2.x - 4.x | consent screen default True; `False` or `"remember"` weakens confused-deputy protection; `allowed_client_redirect_uris=None` accepts the loopback default set, `[]` rejects all [V 4.2.7 proxy.py:358,541] |
| `FastMCP(mask_error_details=...)`, `settings.mask_error_details` | fastmcp 2 - 4 | default False: raw exception text from tool/resource/prompt functions reaches the client; only `ToolError`/`ResourceError`/`PromptError` are intended messages [V 4.2.7 settings.py:207; 2.14 ctor param V] |
| `FastMCP.run(transport="http", host=...)`, `run_http_async(...)`, `http_app(...)` | fastmcp 2 - 4 | `host` default `127.0.0.1`; `host_origin_protection` default False (`settings.http_host_origin_protection=False`); `"auto"` protects loopback binds and explicit allowlists; `True` strict; `allowed_hosts`, `allowed_origins` extend [V 3.4.13, 4.2.7]; fastmcp 2.x does not set up the SDK's transport security [V grep 2.14.7: none] |
| `mcp.run()` stdio transport | all | no network exposure; per-component `auth` checks are skipped on stdio ("STDIO trusts the local execution environment") [V 3.4.13, 4.2.7 `_get_auth_context`] |

## 4. Approval, human-in-the-loop and limits

MCP servers have no approval layer of their own; approval is the CLIENT application's job. Mechanisms present:

| Mechanism | Versions | Default |
|---|---|---|
| `ToolAnnotations.destructiveHint/readOnlyHint` | mcp >=~1.8, fastmcp 2.x+ | unset; hints for the client UI, never enforced by the server [V] |
| `Context.elicit(message, response_type)` | mcp >=1.10 (1.x `ctx.elicit`), mcp 2.x, fastmcp 2.x-4.x | server-initiated user confirmation (`bool` for a plain confirm); depends on client capability; in stateless/JSON-mode HTTP or 2026-07-28 connections raises `NoBackChannelError` instead of hanging [V 2.3.0; C migration L2790]. A destructive tool without `ctx.elicit` and without `destructiveHint` has no confirmation on the server side |
| `Context.sample`/`create_message` | mcp 1.x, 2.x (`@deprecated`, SEP-2577), fastmcp 2.x/3.x | server asks the client's LLM; the client decides (`sampling_callback`/`sampling_handler`). `sampling_handler_behavior` default `"fallback"` (server-side handler used only if the client does not support sampling) [V 3.4.13, 2.14.7]. Removed in fastmcp 4.x: ctor kwarg `sampling_handler` raises `TypeError` [V 4.2.7] |
| Client `sampling_callback` / `elicitation_callback` / `sampling_handler` / `elicitation_handler` | mcp 1.x/2.x `ClientSession`, `Client`; fastmcp `Client` | None = capability not advertised. A client that sets an auto-approving callback (`lambda *a: AcceptedElicitation(...)`) bypasses HITL (flag when unconditional) |
| Server auth: `MCPServer(auth=AuthSettings(...), token_verifier=... or auth_server_provider=...)`; `FastMCP(auth=AuthSettings(...), token_verifier=..., auth_server_provider=...)` | mcp 1.x, 2.x | `auth=None` default = no authentication. With `auth` set, one of `token_verifier`/`auth_server_provider` is required (ValueError); supplying a verifier without `auth` also raises [V 2.3.0 server.py:250-256]. `AuthSettings.required_scopes=None`, `validate_token_resource=None` (audience check is opt-in) [V 2.3.0] |
| `fastmcp.FastMCP(auth=AuthProvider)`: `JWTVerifier`, `RemoteAuthProvider`, `OAuthProvider`, `OAuthProxy`, `OIDCProxy`, `MultiAuth`, provider classes (`GitHubProvider`, `GoogleProvider`, ...) | fastmcp 2.x - 4.x | default `auth=None` = open HTTP endpoint. `JWTVerifier` verifies signature with `public_key`/`jwks_uri`; `required_scopes` optional [V 4.2.7] |
| `fastmcp.server.auth.require_scopes/require_roles/restrict_tag`, component `auth=` | fastmcp 3.x, 4.x (`AuthCheck`) | per-component checks; ignored on stdio [V] |
| `tool(timeout=)`, `Client.call_tool(timeout=)` | fastmcp 3.x+ / client 2.x+ | `None` = no timeout; sync functions get no cancellation [V] |
| `mcp.Client(...)` request timeouts: `float` seconds in 2.x, `timedelta` in 1.x; `read_timeout_seconds` | mcp 1.x, 2.x | library defaults [C migration L1881; U exact numbers]. Default httpx client: 30 s connect, 300 s read [research-mcp.md 3.3] |

## 5. Removed or renamed APIs

| API | Change | Version |
|---|---|---|
| `mcp.server.fastmcp.FastMCP` | renamed `mcp.server.mcpserver.MCPServer`; old module raises | mcp 2.0 [V research-mcp.md, C migration L645] |
| Server ctor `host`, `port`, `sse_path`, `message_path`, `streamable_http_path`, `json_response`, `stateless_http`, `mount_path` | moved to `run()`/`*_app()` | mcp 2.0 [C migration L744-L800] |
| `MCP_*` env vars and `.env` for server `Settings` | no longer read | mcp 2.0 [C L834] |
| `MCPServer.get_context()`, `Context.client_id`, `ProgressContext`, `Context.log(message=)` -> `data=` | removed/renamed | mcp 2.0 [C L882, L1141, L1163, L1184] |
| Lowlevel `Server` decorators (`@server.call_tool()` ...), `request_context` property, `request_handlers` | replaced by ctor `on_*` | mcp 2.0 [C L1305-L1580] |
| `streamablehttp_client` | removed; use `streamable_http_client` | mcp 2.0 [C L2063] |
| WebSocket transport (`websocket_client`, `websocket_server`, `mcp[ws]`) | removed | mcp 2.0 [C L2303] |
| `mcp.types` camelCase fields (`isError`, `inputSchema`, `nextCursor`, `structuredContent`) | snake_case attributes; wire stays camelCase; types live in package `mcp-types` | mcp 2.0 [C L202-L340] |
| FastMCP ctor: `host`, `port`, `sse_path`, `message_path`, `streamable_http_path`, `json_response`, `stateless_http`, `debug`, `log_level`, `on_duplicate_*`, `tool_serializer`, `include_tags`, `exclude_tags`, `tool_transformations` | raise `TypeError` | fastmcp 3.0 [V 3.4.13 `_REMOVED_KWARGS`] |
| FastMCP ctor `sampling_handler`, `sampling_handler_behavior`; `Context.sample`, `sample_step` | removed (no back-channel in 2026-07-28 protocol) | fastmcp 4.0 [V 4.2.7] |
| `@mcp.tool(enabled=...)` | removed | fastmcp 3.0 [V: present 2.14.7, absent 3.4.13] |
| `FastMCP.as_proxy` classmethod | superseded by `create_proxy(target)` ; `as_proxy` absent in 4.2.7 | fastmcp 3.x adds `create_proxy`, 4.x drops `as_proxy`, `import_server` [V] |

## 6. Framework-specific rules worth adding (one line each)

1. `mcp-http-no-auth`: `FastMCP/MCPServer(...)` run over `sse`/`streamable-http`, or `.streamable_http_app()`, without `auth=` (and `token_verifier`/`auth_server_provider`) -> unauthenticated tools (mcp 1.x, 2.x; fastmcp 2-4).
2. `mcp-bind-all-interfaces`: `run(..., host="0.0.0.0")` or non-loopback host, without `transport_security` / `host_origin_protection` -> DNS rebinding and network exposure; auto-protection covers only `127.0.0.1/localhost/::1` (mcp >=1.23; fastmcp `host_origin_protection` default False).
3. `mcp-dns-protection-off`: `TransportSecuritySettings(enable_dns_rebinding_protection=False)` or `host_origin_protection=False` on a non-stdio server (mcp >=1.10, fastmcp 3-4).
4. `mcp-sdk-old-no-dns`: `mcp` pinned `<1.23.0` with an HTTP transport -> no auto DNS-rebinding protection (needs manifest/lockfile).
5. `mcp-resource-path-param`: `@mcp.resource("...{param}...")` whose function opens a path from `param` without `safe_join`, in mcp 1.x and fastmcp <=4 (mcp >=2 rejects `..` by default unless `ResourceSecurity(reject_path_traversal=False)` / `exempt_params`).
6. `mcp-resource-security-off`: `ResourceSecurity(reject_path_traversal=False | reject_absolute_paths=False | reject_null_bytes=False)` or `exempt_params=` on a path-like parameter (mcp >=2.0).
7. `mcp-file-resource-tainted-path`: `FileResource(path=<tainted>)`, `DirectoryResource(path=<tainted>)`, `HttpResource(url=<tainted>)` (mcp 1.x, 2.x).
8. `mcp-tool-param-to-sink`: every parameter of `@mcp.tool` / `Server.call_tool` handlers / `on_call_tool` `params.arguments` is a source; flows to subprocess, open, SQL, eval, httpx are findings (all versions).
9. `mcp-lowlevel-no-validation`: `@server.call_tool(validate_input=False)` (mcp 1.x) or `on_call_tool` that reads `params.arguments` without schema (mcp 2.x).
10. `mcp-annotation-lie`: `readOnlyHint=True` on a tool that reaches a write/exec/network-write sink; missing `destructiveHint=False` is not a lie (default true) (mcp >=1.8, fastmcp 2-4).
11. `mcp-destructive-no-elicit`: tool reaching a destructive sink with no `ctx.elicit`, no `destructiveHint`, over HTTP (mcp >=1.10, fastmcp 2-4).
12. `mcp-client-result-to-llm`: `call_tool` / `read_resource` / `get_prompt` results (`.content`, `.data`, `.contents`, `.messages`) are external content; flag when passed unmodified to an LLM call with tools (mcp 1.x/2.x, fastmcp 2-4).
13. `mcp-client-auto-approve`: `elicitation_callback`/`elicitation_handler` or `sampling_callback`/`sampling_handler` that always accepts, or sampling handler that forwards to an LLM with tools (all versions that have them).
14. `mcp-stdio-command-tainted`: `StdioServerParameters(command|args=<tainted/config>)`, `StdioTransport`, `PythonStdioTransport`, `MCPConfigTransport` from a user-controlled or model-controlled config (all).
15. `mcp-stdio-env-leak`: `StdioServerParameters(env={**os.environ, ...})` or `env=dict(os.environ)` (default env is filtered) (mcp 1.x, 2.x).
16. `mcp-tls-verify-off`: `verify=False` on `fastmcp.Client`, `StreamableHttpTransport`, `SSETransport`; `httpx(verify=False)` passed as `http_client` to SDK (fastmcp 2-4, mcp 1-2).
17. `mcp-openapi-wholesale`: `FastMCP.from_openapi` / `from_fastapi` with default route maps (every route a tool), esp. with `forward_client_headers=True` (4.x default) (fastmcp 2-4).
18. `mcp-proxy-untrusted-backend`: `as_proxy` / `create_proxy` / `mount` of an unpinned remote server: its descriptions/results are injection sources (fastmcp 2-4).
19. `mcp-static-token-verifier`: `StaticTokenVerifier` or `DebugTokenVerifier` in a non-test module (fastmcp 2-4).
20. `mcp-oauthproxy-consent-off`: `OAuthProxy(require_authorization_consent=False | "remember")` or broad `allowed_client_redirect_uris` (fastmcp 2-4).
21. `mcp-error-details-unmasked`: `FastMCP(...)` without `mask_error_details=True` on an HTTP server (fastmcp 2-4; default False).

## 7. YAML sketch (versions as ranges, package key in the range)

```yaml
frameworks:
  - id: mcp-sdk-fastmcp
    packages: {mcp: ">=1.2,<2"}
    server_classes: [mcp.server.fastmcp.FastMCP, mcp.server.fastmcp.server.FastMCP]
    decorators:
      - {call: tool, bare_ok: false, params: model-controlled, annotations_kw: annotations, annotations_since: "1.8"}
      - {call: resource, params: uri-template, path_safe: false}
      - {call: prompt, params: client-controlled}
  - id: mcp-sdk-mcpserver
    versions: {mcp: ">=2.0"}
    server_classes: [mcp.server.mcpserver.MCPServer]
    decorators:
      - {call: tool, bare_ok: false, params: model-controlled}
      - {call: resource, params: uri-template, path_safe: true, security_kw: security, security_class: mcp.server.mcpserver.ResourceSecurity}
      - {call: prompt, params: client-controlled}
  - id: mcp-lowlevel
    classes: [mcp.server.lowlevel.Server, mcp.server.Server]
    handlers: {versions: {mcp: "<2"}, decorators: [call_tool, read_resource, get_prompt], validate_kw: validate_input}
    handlers_v2: {versions: {mcp: ">=2.0"}, ctor_kws: [on_call_tool, on_read_resource, on_get_prompt], tainted: "params.arguments"}
  - id: fastmcp-standalone
    versions: {fastmcp: ">=1.0,<5"}
    server_classes: [fastmcp.FastMCP, fastmcp.server.FastMCP, fastmcp.server.server.FastMCP]
    decorators:
      - {call: tool, bare_ok: true, params: model-controlled, exclude_args_kw: {versions: {fastmcp: ">=2.8,<4"}, kw: exclude_args}, timeout_kw: {versions: {fastmcp: ">=3.0"}, kw: timeout}}
      - {call: resource, params: uri-template}
      - {call: prompt, params: client-controlled}

sources:
  - {id: mcp.client-results, versions: {mcp: ">=1.0"}, calls: [mcp.ClientSession.call_tool, mcp.ClientSession.read_resource, mcp.ClientSession.get_prompt, mcp.Client.call_tool, mcp.Client.read_resource, mcp.Client.get_prompt], taint: {attrs: [content, structuredContent, structured_content, contents, messages], kind: external-content}}
  - {id: fastmcp.client-results, versions: {fastmcp: ">=2.0"}, calls: [fastmcp.Client.call_tool, fastmcp.Client.read_resource, fastmcp.Client.get_prompt], taint: {attrs: [content, data, structured_content, contents, messages], kind: external-content}}
  - {id: mcp.sampling, versions: {mcp: ">=1.2"}, calls: [mcp.server.session.ServerSession.create_message], taint: {attrs: [content], kind: llm-output}}
  - {id: fastmcp.sampling, versions: {fastmcp: ">=2.0,<4"}, calls: [fastmcp.server.context.Context.sample], taint: {attrs: [text, result], kind: llm-output}}
  - {id: mcp.elicit, versions: {mcp: ">=1.10"}, calls: [mcp.server.mcpserver.Context.elicit, mcp.server.fastmcp.Context.elicit], taint: {attrs: [data], kind: user-input}}

dangerous:
  - {id: mcp.file-resource, versions: {mcp: ">=1.2"}, classes: [mcp.server.fastmcp.resources.FileResource, mcp.server.fastmcp.resources.DirectoryResource, mcp.server.mcpserver.resources.FileResource], sink_kw: path, capability: fs-read}
  - {id: mcp.http-resource, versions: {mcp: ">=1.2"}, classes: [mcp.server.fastmcp.resources.HttpResource, mcp.server.mcpserver.resources.HttpResource], sink_kw: url, capability: network-fetch}
  - {id: mcp.resource-security, versions: {mcp: ">=2.0"}, class: mcp.server.mcpserver.ResourceSecurity, defaults: {reject_path_traversal: true, reject_absolute_paths: true, reject_null_bytes: true}, unsafe_values: {reject_path_traversal: false, reject_absolute_paths: false, reject_null_bytes: false}}
  - {id: mcp.stdio-client, versions: {mcp: ">=1.0"}, class: mcp.client.stdio.StdioServerParameters, sink_kws: [command, args], env_default: filtered}
  - {id: mcp.transport-security, versions: {mcp: ">=1.10"}, class: mcp.server.transport_security.TransportSecuritySettings, defaults: {enable_dns_rebinding_protection: true}, auto_enable: {versions: {mcp: ">=1.23.0"}, hosts: ["127.0.0.1", "localhost", "::1"]}, unsafe_values: {enable_dns_rebinding_protection: false}}
  - {id: fastmcp.http-guard, versions: {fastmcp: ">=3.0"}, calls: [fastmcp.FastMCP.run, fastmcp.FastMCP.run_http_async, fastmcp.FastMCP.http_app], kw: host_origin_protection, default: false, modes: [true, false, auto]}
  - {id: fastmcp.openapi, versions: {fastmcp: ">=2.0"}, calls: [fastmcp.FastMCP.from_openapi, fastmcp.FastMCP.from_fastapi], capability: http-api-wrapper, risky_kws: {forward_client_headers: {default_since: "4.0", default: true}}}
  - {id: fastmcp.proxy, versions: {fastmcp: ">=2.0"}, calls: [fastmcp.FastMCP.as_proxy, fastmcp.server.create_proxy, fastmcp.FastMCP.mount], taint_in: external-content}
  - {id: fastmcp.token-verifiers-dev, versions: {fastmcp: ">=2.0"}, classes: [fastmcp.server.auth.StaticTokenVerifier, fastmcp.server.auth.DebugTokenVerifier], status: dev-only}
  - {id: fastmcp.oauth-proxy, versions: {fastmcp: ">=2.0"}, class: fastmcp.server.auth.OAuthProxy, kw: require_authorization_consent, default: true, unsafe_values: [false, remember]}

approval:
  - {id: mcp.elicit, versions: {mcp: ">=1.10"}, calls: [Context.elicit], note: "client capability required; NoBackChannelError in stateless/2026-07-28 (mcp>=2)"}
  - {id: mcp.server-auth, versions: {mcp: ">=1.0"}, ctors: [mcp.server.fastmcp.FastMCP, mcp.server.mcpserver.MCPServer], kw: auth, default: null}
  - {id: fastmcp.server-auth, versions: {fastmcp: ">=2.0"}, ctor: fastmcp.FastMCP, kw: auth, default: null, component_auth: {versions: {fastmcp: ">=3.0"}, kw: auth, skipped_on: stdio}}

removed:
  - {id: mcp.fastmcp-module, versions: {mcp: ">=2.0"}, path: mcp.server.fastmcp, replacement: mcp.server.mcpserver.MCPServer}
  - {id: fastmcp.ctor-transport-kws, versions: {fastmcp: ">=3.0"}, kws: [host, port, sse_path, message_path, streamable_http_path, json_response, stateless_http, debug, log_level, tool_serializer, include_tags, exclude_tags, tool_transformations]}
  - {id: fastmcp.sampling, versions: {fastmcp: ">=4.0"}, paths: [fastmcp.server.context.Context.sample, fastmcp.FastMCP(sampling_handler)]}
```

## 8. Unverified

- Exact first mcp version of `FastMCP` (stated 1.2.0 present, 1.0/1.1 not downloaded), `ToolAnnotations` (between 1.2.0 and 1.9.4), `Context.elicit` (1.9.4 not checked; 1.10.1 present), DNS auto-enable (between 1.10.1 and 1.23.0).
- fastmcp 2.x tool `exclude_args` first version (present in 2.14.7; 2.0.0 lacks it), `DebugTokenVerifier` and `forward_client_headers` default in 2.x/3.x, `raise_on_error` default of `Client.call_tool` in 2.x.
- Whether `%2F`-encoded `/` bypasses the 1.x template regex (regex is on the already-decoded URI string; not run).
- `ResourceSecurity` defaults for fastmcp 4.x (class referenced by `research-mcp.md`, not re-read).

