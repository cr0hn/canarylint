# MCP Ecosystem Research: MCP Python SDK & FastMCP

Purpose: exact API names and configuration shapes for the agentcanary framework adapters
covering the MCP official Python SDK (`mcp` package) and FastMCP (`fastmcp` package).

## Versions verified against

| Package | Version | How verified |
|---|---|---|
| modelcontextprotocol/python-sdk | **v2.3.0** (latest tag; commit `77001c9`, 2026-11-05) | shallow clone of the GitHub repo at tag `v2.3.0`; decorator/constructor lines identical on `main` (post-tag drift on `server.py` is docs-strings/error-codes only, diffed) |
| PrefectHQ/fastmcp | **v4.2.7** (latest tag, 2026-12-04; commit `8202f04`, 2026-12-05) | shallow clone of the GitHub repo; facts read from `fastmcp_slim/fastmcp/…` sources at `main` ≈ `v4.2.7` (drift since tag touches docs/changelog/scripts only) |

**Breaking change, SDK v2 (confirmed):** the SDK's old `mcp.server.fastmcp.FastMCP` module was
**removed in mcp 2** — the shim at `mcp/server/fastmcp.py` now raises `ModuleNotFoundError` on any
import, with the message: `FastMCP is now mcp.server.mcpserver.MCPServer`.
Source: https://github.com/modelcontextprotocol/python-sdk/blob/v2.3.0/src/mcp/server/fastmcp.py
Adapters must key on `mcp.server.mcpserver.MCPServer` (SDK) and `fastmcp.server.server.FastMCP`
(FastMCP) as two distinct, non-compatible class hierarchies.

## 1. Server classes and constructor fields

### 1.1 Official SDK — `MCPServer`

- Import path: `from mcp.server.mcpserver import MCPServer` — Verified
- Source: https://github.com/modelcontextprotocol/python-sdk/blob/v2.3.0/src/mcp/server/mcpserver/server.py (class at line 157) — Verified

Constructor keyword parameters (positional-allowed, `*`-keywords noted) — all read from the
actual `def __init__` — Verified:

```python
MCPServer(
    name: str | None = None,            # positional slot 1
    title: str | None = None,
    description: str | None = None,
    instructions: str | None = None,
    website_url: str | None = None,
    icons: list[Icon] | None = None,
    version: str = "",                  # NOTE: default is "" (empty), not None
    auth_server_provider: OAuthAuthorizationServerProvider[...] | None = None,
    token_verifier: TokenVerifier | None = None,
    *,                                  # everything below is keyword-only
    tools: list[Tool] | None = None,
    resources: list[Resource] | None = None,
    extensions: Sequence[Extension] | None = None,
    debug: bool = False,
    log_level: Literal["DEBUG","INFO","WARNING","ERROR","CRITICAL"] = "INFO",
    warn_on_duplicate_resources: bool = True,
    warn_on_duplicate_tools: bool = True,
    warn_on_duplicate_prompts: bool = True,
    dependencies: list[str] | None = None,
    lifespan: Callable[[MCPServer[T]], AbstractAsyncContextManager[T]] | None = None,
    auth: AuthSettings | None = None,
    resource_security: ResourceSecurity = DEFAULT_RESOURCE_SECURITY,
    request_state_security: RequestStateSecurity | None = None,
    cache_hints: Mapping[CacheableMethod, CacheHint] | None = None,
    subscriptions: SubscriptionBus | Literal[False] | None = None,
    middleware: Sequence[ServerMiddleware[Any]] | None = None,
)
```

- The server's internal config object is `MCPServer.settings`, a pydantic `Settings` model
  (`src/mcp/server/mcpserver/server.py`, class at line 111) with fields: `debug`, `log_level`,
  `warn_on_duplicate_resources`, `warn_on_duplicate_tools`, `warn_on_duplicate_prompts`,
  `dependencies`, `lifespan`, `auth` — Verified. It is constructed from the constructor args;
  there is **no** env-var-file-driven `Settings` layer in SDK v2 (fields mirror constructor args).

### 1.2 FastMCP — `FastMCP`

- Import path: `from fastmcp import FastMCP` (re-exported in `fastmcp/__init__.py`) — Verified
- Class source: `fastmcp_slim/fastmcp/server/server.py` (class `FastMCP(AggregateProvider, ExtensionsMixin, LifespanMixin, MCPOperationsMixin, TransportMixin)`).
  https://github.com/PrefectHQ/fastmcp/blob/v4.2.7/fastmcp_slim/fastmcp/server/server.py — Verified
- Docs: https://gofastmcp.com/servers/server (HTTP 200; parameter table present) — Verified

Constructor parameters (read from `def __init__`) — Verified:

```python
FastMCP(
    name: str | None = None,          # positional slot 1
    instructions: str | None = None,  # positional slot 2 (NOTE: no `description` like the SDK)
    *,
    version: str | int | float | None = None,   # NOTE: default None, unlike SDK's ""
    website_url: str | None = None,
    icons: list[mcp_types.Icon] | None = None,
    auth: AuthProvider | None = None,
    middleware: Sequence[Middleware] | None = None,
    providers: Sequence[Provider] | None = None,
    transforms: Sequence[Transform] | None = None,
    lifespan: LifespanCallable | Lifespan | None = None,
    tools: Sequence[Tool | Callable] | None = None,
    on_duplicate: DuplicateBehavior | None = None,   # "warn" default resolution
    mask_error_details: bool | None = None,
    dereference_schemas: bool = True,
    strict_input_validation: bool | None = None,
    list_page_size: int | None = None,
    resource_security: ResourceSecurity | None = DEFAULT_RESOURCE_SECURITY,
    request_state_security: RequestStateSecurity | None = None,
    cache_ttl: int | None = None,
    cache_scope: Literal["public","private"] | None = None,
    tasks: bool | None = None,
    session_state_store: AsyncKeyValue | None = None,
    client_log_level: mcp_types.LoggingLevel | None = None,
    experimental_capabilities: dict[str, dict[str, Any]] | None = None,
    **kwargs,   # unknown kwargs raise via _check_removed_kwargs
)
```

- FastMCP's settings object: `fastmcp.settings`, a pydantic-settings `Settings` with
  **env prefix `FASTMCP_`** and `.env` file (default `FASTMCP_ENV_FILE=.env`) — Verified.
  Key transport-related settings fields (source `fastmcp_slim/fastmcp/settings.py`): `transport:
  Literal["stdio","http","sse","streamable-http"] = "stdio"`, `host = "127.0.0.1"`, `port = 8000`,
  `sse_path = "/sse"`, `message_path = "/messages/"`, `streamable_http_path = "/mcp"`,
  `debug = False`, `json_response = False`, `stateless_http = False`,
  `http_host_origin_protection: bool | "auto" = False`, `http_allowed_hosts: list[str] | None`,
  `http_allowed_origins: list[str] | None`, `http_session_idle_timeout` (`"auto"` default) — Verified.
  So every setting is overridable via `FASTMCP_<NAME>` environment variables — Verified (mechanism),
  exact per-field env names derived mechanically (`FASTMCP_` + upper snake case).

## 2. Declaration decorators

### 2.1 Official SDK — `MCPServer` (source `src/mcp/server/mcpserver/server.py`, `v2.3.0`)

**`@server.tool()`** — Verified (method at line 669). Must be *called* (`@server.tool()`, not bare
`@server.tool`; bare use raises `TypeError`):

```python
def tool(self,
    name: str | None = None,         # defaults to function name
    title: str | None = None,
    description: str | None = None,
    annotations: ToolAnnotations | None = None,
    icons: list[Icon] | None = None,
    meta: dict[str, Any] | None = None,
    structured_output: bool | None = None,   # None = auto from return annotation
) -> Callable[[_CallableT], _CallableT]
```

- No `tags`, no `timeout`, no `version` parameters — Verified. A Context is injected by adding a
  parameter annotated `Context` (type `from mcp.server.mcpserver import Context`-family) — Verified docstring.
- Source: https://github.com/modelcontextprotocol/python-sdk/blob/v2.3.0/src/mcp/server/mcpserver/server.py

**`@server.resource("uri")`** — Verified (method at line 788). First positional `uri` is required;
`{param}` in the URI makes it a template (RFC 6570 template parsing; `{?...}` / `{&...}` query
variables supported; mismatched template/function params raise `ValueError`):

```python
def resource(self, uri: str, *,
    name: str | None = None, title: str | None = None,
    description: str | None = None, mime_type: str | None = None,
    icons: list[Icon] | None = None, annotations: Annotations | None = None,
    meta: dict[str, Any] | None = None,
    security: ResourceSecurity | None = None,   # template params path-safety; falls back to server's resource_security
) -> Callable[[_CallableT], _CallableT]
```

**`@server.prompt()`** — Verified (method at line 968). Must be called:

```python
def prompt(self,
    name: str | None = None, title: str | None = None,
    description: str | None = None, icons: list[Icon] | None = None,
) -> Callable[[_CallableT], _CallableT]
```

- No `tags`/`meta`/`annotations` on SDK prompts — Verified.

### 2.2 FastMCP — `FastMCP` (source `fastmcp_slim/fastmcp/server/server.py`, ≈ v4.2.7)

**`@mcp.tool`** — Verified (method at line 2237). Supports *both* bare `@server.tool` and called
forms (`@server.tool()`, `@server.tool("name")`, `@server.tool(name="name")`,
`server.tool(fn, name=...)`) via a `name_or_fn` first parameter:

```python
def tool(self, name_or_fn: str | AnyFunction | None = None, *,
    name: str | None = None,
    version: str | int | None = None,        # FastMCP-only; SDK v2 tool() has none
    title: str | None = None,                # docs ParamFields name this "title"
    description: str | None = None,
    icons: list[mcp_types.Icon] | None = None,
    tags: set[str] | None = None,            # FastMCP-only
    output_schema: dict[str, Any] | NotSetT | None = NotSet,
    annotations: ToolAnnotations | dict[str, Any] | None = None,
    meta: dict[str, Any] | None = None,
    app: AppConfig | dict[str, Any] | bool | None = None,   # UI/app config -> meta["ui"]
    task: bool | TaskConfig | None = None,   # background task support
    timeout: float | None = None,            # seconds; FastMCP-only
    auth: AuthCheck | list[AuthCheck] | None = None,
    run_in_thread: bool = True,
) -> Callable[[AnyFunction], FunctionTool]
```

- Docs page: https://gofastmcp.com/servers/tools (matches source; docs table shows `name`,
  `description`, `tags`, `meta`, `annotations`, `output_schema`, `timeout`, `enabled`-style flags
  handled per-version) — Verified against source. `*args`/`**kwargs` functions are NOT supported
  as tools — Verified (docs + decorator docs).

**`@mcp.resource("uri")`** — Verified (method at line 2353). Same calling conventions as `tool`
(uri is the required first positional):

```python
def resource(self, uri: str, *,
    name: str | None = None,
    version: str | int | None = None,
    title: str | None = None,
    description: str | None = None,
    icons: list[mcp_types.Icon] | None = None,
    mime_type: str | None = None,
    tags: set[str] | None = None,                    # FastMCP-only
    annotations: Annotations | dict[str, Any] | None = None,
    meta: dict[str, Any] | None = None,
    app: AppConfig | dict[str, Any] | bool | None = None,
    auth: AuthCheck | list[AuthCheck] | None = None,
    security: ResourceSecurity | InheritSecurity = INHERIT_SECURITY,
) -> Callable[[F], F]
```

- Templates: `{param}` (single segment) and `{param*}` (wildcard, multi-segment) — Verified (docs
  https://gofastmcp.com/servers/resources and source).
- Docs page: https://gofastmcp.com/servers/resources — Verified.

**`@mcp.prompt`** — Verified (method at line 2513). Same calling conventions:

```python
def prompt(self, name_or_fn: str | AnyFunction | None = None, *,
    name: str | None = None,
    version: str | int | None = None,
    title: str | None = None,
    description: str | None = None,
    icons: list[mcp_types.Icon] | None = None,
    tags: set[str] | None = None,
    meta: dict[str, Any] | None = None,
    auth: AuthCheck | list[AuthCheck] | None = None,
) -> Callable[[AnyFunction], FunctionPrompt]
```

- Prompt *arguments* are declared as normal function parameters with defaults + type annotations;
  no separate `arguments=[...]` field on the decorator — Verified.
- Docs page: https://gofastmcp.com/servers/prompts — Verified.

### 2.3 Adapter-discriminating differences (all Verified above)

| Aspect | SDK `MCPServer` | FastMCP `FastMCP` |
|---|---|---|
| bare-decorator form | `@server.tool()` must be called | `@server.tool` also legal |
| `tags` | no | yes (`set[str]`) on tool/resource/prompt |
| `version` param | no | yes on tool/resource/prompt |
| `timeout` (s) on tool | no | yes |
| `title` | yes | yes |
| resource `uri` | required, templating via `{param}` (+ RFC 6570 `{?…}`/`{&…}`) | required, `{param}` + `{param*}` wildcards |
| prompt args | function parameters | function parameters |
| `Context` injection | annotate a param `Context` | annotate a param `Context` |

## 3. Transports: stdio vs HTTP

### 3.1 SDK `MCPServer.run()` — Verified (source lines 365–424)

```python
server.run(transport="stdio")            # default; sync API, anyio-run
server.run(transport="streamable-http", host="127.0.0.1", port=8000,
           streamable_http_path="/mcp", json_response=False, stateless_http=False,
           event_store=None, retry_interval=None, max_request_body_size=…,
           session_idle_timeout=None, max_sessions=None,
           transport_security=None)
server.run(transport="sse", host=…, port=…, sse_path="/sse", message_path="/messages/",
           max_request_body_size=…, transport_security=None)   # legacy
```

- Valid `transport` literals: `"stdio" | "sse" | "streamable-http"` — Verified.
- stdio has **no** extra options (overload `run(transport: Literal["stdio"] = ...)`) — Verified.
- Async equivalents `run_stdio_async()` (line 1074) / `run_sse_async()` (1083) /
  `run_streamable_http_async()` (1113) — Verified.
- Starlette apps for ASGI hosting: `MCPServer.streamable_http_app()` (line 1288) and
  `MCPServer.sse_app()` (line 1153) — Verified.

### 3.2 FastMCP `TransportMixin.run()` — Verified (source
`fastmcp_slim/fastmcp/server/mixins/transport.py`, `run` line 107, `run_http_async` line 253)

```python
mcp.run()                        # transport defaults to fastmcp.settings.transport ("stdio")
mcp.run(transport="stdio", show_banner=True)
mcp.run(transport="http", host="127.0.0.1", port=8000, path="/mcp", json_response=False,
        stateless_http=False, log_level=…, uvicorn_config=None, middleware=None,
        host_origin_protection=None, allowed_hosts=None, allowed_origins=None, sockets=None)
mcp.run(transport="sse", …)              # legacy alias
mcp.run(transport="streamable-http", …)  # legacy alias -> same HTTP path
```

- Valid `transport` literals: `"stdio" | "http" | "sse" | "streamable-http"` — Verified.
- `"http"` is the modern name; `"streamable-http"` is accepted as an alias — Verified.
- `stateless` is accepted as an alias of `stateless_http` — Verified (docstring in `run_http_async`).

### 3.3 Clients

**SDK client** — `from mcp import Client` (`src/mcp/client/client.py`, class at line 268).
It accepts a URL string (Streamable HTTP), a `StdioServerParameters`, a `Transport`, or an
in-process server — Verified. stdio params (`src/mcp/client/stdio.py`, `StdioServerParameters`
dataclass, lines ~95–110): `command: str`, `args: list[str] = []`,
`env: dict[str,str] | None` (merged over `get_default_environment()`), `cwd: str | Path | None`,
`encoding="utf-8"`, `encoding_error_handler="strict"` — Verified. HTTP entry point:
`streamable_http_client(url, *, http_client: httpx2.AsyncClient | None, terminate_on_close=True,
max_sse_event_size=…)`; default client built by `mcp.shared._httpx_utils.create_mcp_http_client()`
(30 s connect/write/pool, 300 s read; custom TLS/headers set by passing your own `httpx2.AsyncClient`) — Verified.

**FastMCP client** — `from fastmcp import Client` (`client/client.py`, class at line ~437).
Transports in `fastmcp.client.transports`: `StdioTransport(command, args, env=None, cwd=None,
keep_alive=None, log_file=None)` (line 25 of `transports/stdio.py`),
`StreamableHttpTransport(url, headers, auth, httpx_client_factory, verify, *,
max_sse_event_size=1 MiB)` (line 32 of `transports/http.py`), `SSETransport(url, headers, auth,
sse_read_timeout, httpx_client_factory, verify)` (line 34 of `transports/sse.py`),
`MCPConfigTransport` (JSON-config based) — Verified.

## 4. TLS verification option on HTTP clients

- **SDK v2: no `verify` parameter exists** on `streamable_http_client` / `sse_client` / the
  `Client` class. TLS is controlled entirely by the passed/constructed `httpx2.AsyncClient`
  (e.g. `httpx2.AsyncClient(verify=False)`) — Verified (grepped `verify` across
  `src/mcp/client/`: zero hits except the FastMCP-side comment).
- **FastMCP: `verify: ssl.SSLContext | bool | str | None = None`** on:
  - `Client(transport, verify=…)` (applies to HTTP transports; errors for non-HTTP transports) — Verified (`client/client.py` line 457)
  - `StreamableHttpTransport(…, verify=…)` — Verified
  - `SSETransport(…, verify=…)` — Verified
  - Semantics: `False` disables verification, a `str` is a CA-bundle path, an
    `ssl.SSLContext` gives full control; `None` = httpx default (OS trust store). Ignored (with a
    `UserWarning`) when `httpx_client_factory` is also provided — Verified (source docstrings).
  - Docs: https://gofastmcp.com/clients/transports (“SSL Verification” section, HTTP 200) — Verified.

## 5. JSON configuration files for declaring MCP servers

### 5.1 Canonical schema (`mcpServers` wrapper)

- FastMCP implements the canonical format in `fastmcp_slim/fastmcp/mcp_config.py` — Verified:
  ```json
  { "mcpServers": { "<name>": {
        "command": "npx", "args": ["-y", "@my/server"],
        "env": {"API_KEY": "secret"},
        "cwd": "...", "timeout": 30000, "keep_alive": true,
        "description": "...", "icon": "...", "authentication": {...}   // stdio variant
  } } }
  ```
  - `StdioMCPServer` fields: `command` (required), `args`, `env`, `transport: "stdio"`
    (or `type: "stdio"` accepted as alternative), `cwd`, `timeout` (ms), `keep_alive`,
    `description`, `icon`, `authentication`; `model_config = ConfigDict(extra="allow")` — Verified.
  - `RemoteMCPServer` fields: `url` (required), `transport: "http" | "streamable-http" | "sse"`,
    `headers`, `auth` (bearer string / `"oauth"` / httpx Auth), `sse_read_timeout`, `timeout` (ms),
    `max_sse_event_size`, `description`, `icon`, `authentication` — Verified.
  - `MCPConfig` accepts files with or without the `mcpServers` wrapper (root-level server entries
    are wrapped automatically) — Verified (model validator).
- Claude Code: `mcpServers` wrapper in `.mcp.json` (project root) and `~/.claude.json`;
  `type: "streamable-http"` accepted as alias of `"http"` — Verified.
  Source: https://code.claude.com/docs/en/mcp (HTTP 200).

### 5.2 Environment-variable interpolation

- **Claude Code** (`.mcp.json`): `${VAR}` and `${VAR:-default}` (default form) expand inside
  `command`, `args`, `env`, `url`, and `headers` values — Verified.
  Source: https://code.claude.com/docs/en/mcp, section “Environment variable expansion in
  `.mcp.json`”. Unset without default: server still loads with unexpanded `${VAR}` text and a
  warning. Empty-string variables count as set. Credential variables
  (`ANTHROPIC_AUTH_TOKEN`, etc.) read as empty in `url`/`headers` — Verified.
- **Claude Desktop** (`claude_desktop_config.json`): **no interpolation**; docs instead tell users
  to add the expanded value to the server's `env` block manually (Windows `${APPDATA}` guidance
  confirms values are literal) — Verified.
  File paths — Verified: macOS `~/Library/Application Support/Claude/claude_desktop_config.json`,
  Windows `%APPDATA%\Claude\claude_desktop_config.json`,
  Linux `~/.config/Claude/claude_desktop_config.json`
  (source: https://modelcontextprotocol.io/quickstart/user).
- **FastMCP `MCPConfig`**: no variable interpolation in `mcp_config.py` (values pass through as
  typed; `env: dict[str, Any]` verbatim) — Verified.
- **VS Code**: the workspace-root `.mcp.json` portable form **rejects `${...}` expressions**;
  references are entered via the Copilot MCP configuration form instead — Verified.
  Source: https://code.visualstudio.com/docs/copilot/reference/mcp-configuration (HTTP 200).

### 5.3 Config file locations (per client)

| Client | Location | Key | Interpolation of `${VAR}` | Verified? |
|---|---|---|---|---|
| Claude Code (project) | `.mcp.json` at project root | `mcpServers` | yes, `${VAR}` / `${VAR:-default}` in command/args/env/url/headers | Verified — https://code.claude.com/docs/en/mcp |
| Claude Code (user) | `~/.claude.json`, `~/.claude/settings.json` | `mcpServers` | yes (same engine) | Verified — same page |
| Claude Desktop | `~/Library/Application Support/Claude/claude_desktop_config.json` (macOS), `%APPDATA%\Claude\claude_desktop_config.json` (Windows), `~/.config/Claude/claude_desktop_config.json` (Linux) | `mcpServers` | no | Verified — https://modelcontextprotocol.io/quickstart/user |
| VS Code (Copilot, project) | workspace-root `.mcp.json` | `mcpServers` | workspace-root form rejects `${...}` | Verified — https://code.visualstudio.com/docs/copilot/reference/mcp-configuration |
| VS Code (Copilot, user) | Copilot user `mcp-config.json` (guided setup creates it) | `mcpServers` | via config form, not file expressions | Verified — same page (`.vscode/mcp.json` and profile `mcp.json` belong to the deprecated Local harness) |
| Cursor | `~/.cursor/mcp.json` (global), `.cursor/mcp.json` (project) | `mcpServers` (fields: `command`, `args`, `env`, `url`/`headers`) | not documented as expanding variables | Schema Verified (https://cursor.com/docs/mcp, HTTP 200, shows `mcpServers` with `command`/`args`/`env`); file paths Unverified below |
| FastMCP programmatic | `MCPConfig` pydantic model (`fastmcp.mcp_config`) / `MCPConfigTransport` | `mcpServers` (wrapper optional) | none | Verified — source `fastmcp_slim/fastmcp/mcp_config.py` |

## Unverified

- **Cursor config file paths** (`~/.cursor/mcp.json` global / `.cursor/mcp.json` project root):
  the Cursor docs page (https://cursor.com/docs/mcp) rendered through a Cloudflare-blocked SPA, so
  the literal paths could not be read from the official page in this session. The `mcpServers`
  entry schema (`command`, `args`, `env`) shown in the doc snippet is confirmed; the paths are not.
  Re-check at https://cursor.com/docs/mcp/planning-your-mcp-setup. [Unverified]
- **`enabled: bool` as a decorator argument** on FastMCP tool/resource/prompt decorators: recent
  FastMCP docs versions describe enabling/disabling via `server.enable()/server.disable()` and a
  visibility API (`docs/servers/tools.mdx`), and the decorator signatures verified at v4.2.7 carry
  **no** `enabled` parameter. If your adapter must support an `enabled=…` decorator kwarg, pin the
  docs claim to a specific FastMCP version before trusting it. [Unverified for other versions]
- **SDK `ToolAnnotations` / `Annotations` field sets** (e.g. `readOnlyHint`, `destructiveHint`):
  the types are verified to exist and be accepted by `@server.tool(annotations=…)` /
  `@server.resource(annotations=…)`, but the full field lists were not enumerated here. Read
  `src/mcp/types.py` in `modelcontextprotocol/python-sdk@v2.3.0` before validating annotation
  spelling. [Partially verified]
- **FastMCP `Transport` alias type surface**: `from fastmcp.server.server import Transport` appears
  only under `TYPE_CHECKING` in `mixins/transport.py`; do not rely on importing it at runtime.
  [Verified-as-code, runtime import not exercised]
- **Claude Code credential variable allow-list** for empty-read behavior in `url`/`headers`
  (section “Credential variables that read as empty”) lists specific names (`ANTHROPIC_AUTH_TOKEN`,
  …); the list was not copied exhaustively here. See
  https://code.claude.com/docs/en/mcp#credential-variables-that-read-as-empty. [Partially verified]
- **HTTP status of `https://gofastmcp.com/` doc pages**: all cited FastMCP doc pages
  (`/servers/server`, `/servers/tools` content verified via repo mirrors at
  `docs/servers/*.mdx`, `/clients/transports`) returned HTTP 200 or were verified from the
  repository's own docs sources at v4.2.7, not from the live site render. [Verified as sources]
