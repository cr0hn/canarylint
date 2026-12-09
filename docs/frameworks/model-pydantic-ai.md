# Security model: Pydantic AI (versioned)

Scope: static analysis of agent APPLICATIONS built on Pydantic AI, not the library.
Method: `pip download --no-deps` of `pydantic-ai-slim` 0.0.14, 0.0.20, 0.0.30, 0.0.40,
0.0.55, 0.1.0 .. 0.7.0, 0.8.1, 1.0.0, 1.1.0, 1.8.0, 1.20.0, 2.0.0, 2.79.0 (latest);
source read, never installed. Official V1 to V2 map fetched from `docs/migration.md` of
pydantic/pydantic-ai (2026-12-07). Evidence: the raw excerpts (not published)
(files 01-11, cited as [E01]..[E11]). Tags: [V] read in source, [C] changelog/docs only,
[U] not verified.
`pydantic-ai` (meta package) depends on `pydantic-ai-slim`; the import root is `pydantic_ai`
for both. `pydantic-graph` was not source-audited [U].

## 0. Version map

| Era | Versions | Shape |
|---|---|---|
| 0.0.x | 0.0.6 .. 0.0.55 | `Agent(result_type=..., result_tool_name=...)`, `result.data`, `tools=`, `@agent.tool`; `mcp_servers=` from 0.0.55 [E03] |
| 0.1 .. 0.5 | 0.1.0 .. 0.5.x | `output_type=`, `.output` introduced; old names deprecated; `toolsets` / `FunctionToolset` from 0.5.0 [E04, E05] |
| 0.6 .. 0.8 | 0.6.0 .. 0.8.1 | deprecated `result_*` / `.data` REMOVED in 0.6.0; `builtin_tools=` from 0.7.0 [E04, E09] |
| 1.x | 1.0.0 .. 1.107.x | stable API; deferred tools / approval; `Agent(mcp_servers=)` gone; most V2 removals deprecated by 1.100.0 [C E01] |
| 2.x | 2.0.0 .. 2.79.0 | `capabilities=`, `native_tools`, `MCPToolset`; many 1.x names raise `ImportError` [E01, E02] |

Version notes found: first version having each symbol (bisect over the wheels above, so
"first" means "first of those sampled"): `MCPServerStdio` 0.0.55; `ToolOutput` 0.1.0;
`prepare_tools` Agent arg 0.3.0; `FunctionToolset` 0.5.0; `CodeExecutionTool` 0.7.0;
`requires_approval`, `ExternalToolset`, `DeferredToolRequests`, `ToolApproved` 1.0.0;
`run_stream_events` 1.1.0 (absent in 1.0.0); `MCPToolset`, `WebFetchTool`,
`AbstractCapability` 2.0.0 [E05]. Exact intermediate boundaries (e.g. 0.4.x, 1.0.x vs 1.1)
are [U].

## 1. Tool definitions and model-controlled parameters

All tool arguments are produced by the model (prompt-injection reachable). The first
parameter `ctx: RunContext[Deps]` is NOT model-controlled; every other parameter is,
validated by Pydantic against the signature (types constrain shape, not intent).

| Qualified path | Versions | Notes |
|---|---|---|
| `pydantic_ai.Agent.tool` (decorator, first param `RunContext`) | all (0.0.6+) | params except ctx model-controlled; kwargs `retries`, `prepare` (all); `name`, `strict`, `docstring_format` (by 0.8); `requires_approval` (>=1.0.0); `sequential`, `timeout`, `args_validator`, `defer_loading`, `metadata` (2.x) [E05] |
| `pydantic_ai.Agent.tool_plain` | all | same, no ctx; model-controlled params only |
| `pydantic_ai.Tool(function, takes_ctx=, max_retries=, prepare=, strict=, requires_approval=)` | all; `requires_approval` >=1.0.0 | passed via `Agent(tools=[...])`; `Tool.from_schema` exists in 2.x [C E01] |
| `pydantic_ai.toolsets.FunctionToolset` (`.tool`, `.tool_plain`, `tools=`) | >=0.5.0 | `requires_approval` default False [V E05] |
| `Agent(toolsets=[...])` | >=0.5.0 | any `AbstractToolset` (function, MCP, external, combined) |
| `pydantic_ai.toolsets.ExternalToolset` | >=1.0.0 | tool executed outside the run: calls come back as `DeferredToolRequests.calls` [E06] |
| `pydantic_ai.toolsets.DeferredToolset` | <2.0.0 (name `pydantic_ai.toolsets.external.DeferredToolset`) | replaced by `ExternalToolset` [C E01] |
| `Agent(output_type=fn)` / `ToolOutput(fn)` / `[fnA, fnB]` | >=0.1.0 | output functions are exposed as `final_result*` tools: their params are model-controlled too; the function runs with model args (treat as a tool) [U exact name] |
| `pydantic_ai.mcp.MCPServerStdio / MCPServerSSE / MCPServerStreamableHTTP` | 0.0.55 .. 1.x (`MCPServerHTTP` deprecated 0.4, alias of SSE) | tools come from the remote server; args model-controlled; stdio spawns `command` [E08] |
| `pydantic_ai.mcp.MCPToolset(client, ...)` | >=2.0.0 | FastMCP-based; URL / script path / FastMCP server / pre-built `fastmcp.Client` [E08] |
| `pydantic_ai.ext.langchain.tool_from_langchain` / `LangChainToolset` | present in 2.79 | wraps LangChain tools; their args are model-controlled [E10]; version bounds [U] |
| `pydantic_ai.ext.aci.tool_from_aci`, `ACIToolset` | <2.0.0 | removed in V2 [C E01] |
| `pydantic_ai.capabilities.Toolset / MCP` | >=2.0.0 | capability wrappers over toolsets / MCP [V file list E10] |
| `prepare=` callback on a tool, `Agent(prepare_tools=)` (0.3 .. 1.x) / `PrepareTools` capability (2.x) | see left | runs per step, decides which tools the model sees; NOT an authorization check for the call args [E05] |

`ModelRetry` raised inside a tool sends the message back to the model, not the user.

## 2. Sources: model output and external content

| Path | Versions | Notes |
|---|---|---|
| `Agent.run`, `run_sync`, `Agent.iter`, `run_stream` result `.data` | `.data` 0.0.x .. 0.5.x (deprecated 0.1.0, removed 0.6.0) | model output (`str` or the `output_type` instance) [E04] |
| `AgentRunResult.output` (`await agent.run(...)`, `run_sync`) | >=0.1.0 | model output, tainted; with `output_type=SomeModel` it is validated shape only [E04] |
| `StreamedRunResult` from `async with agent.run_stream(...)`: `.stream_output()`, `.get_output()`, `.stream_text()` | `.stream`/`.get_output` <2.0; `stream_output` >=2.0.0 [C E01] | streamed model output |
| `agent.run_stream_events(...)` events (`PartDeltaEvent`, `FunctionToolResultEvent`, `FinalResultEvent`) | >=1.1.0; context manager only in 2.x [C E01] | model text and tool results |
| `result.all_messages()`, `new_messages()`, `ModelResponse.parts` (`TextPart.content`, `ToolCallPart.args`) | all | raw model output / tool args |
| `ToolReturnPart.content`, `RetryPromptPart.content` | all | tool results fed back; carry external content |
| Return value of a tool that fetches / reads / queries | all | external content: injection source |
| `pydantic_ai.common_tools.duckduckgo.duckduckgo_search_tool`, `tavily_search_tool`, `exa_search_tool` | present in 2.79 (and 1.x) [U per version] | return web content [E10] |
| `pydantic_ai.common_tools.web_fetch.web_fetch_tool` | present in 2.79; 2.0.0 [V] | fetches model-chosen URLs; HTML to markdown [E10] |
| `pydantic_ai.native_tools.WebSearchTool` (1.x: `pydantic_ai.builtin_tools.WebSearchTool`, >=0.7.0) | see section 3 | results are provider-side, arrive as `NativeToolReturnPart` (1.x: `BuiltinToolReturnPart`) |
| MCP tool results, MCP sampling requests, resources | 0.0.55+ | remote server content; sampling requests are server-chosen prompts [E08] |

## 3. Dangerous components and safety knobs

| Component | Versions | Danger | Knobs and defaults |
|---|---|---|---|
| `MCPServerStdio(command, args, env=None, cwd=None, ...)` | 0.0.55 .. 1.x | spawns a local subprocess | `env=None` means the subprocess does NOT inherit parent env ("By default the subprocess will not inherit any environment variables"); `allow_sampling: bool = True` (server may ask the agent's model to generate); `max_retries=1`; `timeout=5`, `read_timeout=300`; `tool_prefix=None`; `process_tool_call=None` (hook to wrap/deny calls) [V E08] |
| `MCPServerSSE`, `MCPServerStreamableHTTP` (`url, headers, http_client`) | 0.0.55 .. 1.x | remote server whose tool list and results are untrusted; headers carry credentials | same knobs as above; `allow_sampling=True` default |
| `MCPToolset(client, ...)` | >=2.0.0 | any transport incl. local stdio script and OAuth | `max_retries=None` (inherits agent), `tool_error_behavior='retry'`, `sampling_model=None` / `sampling_handler=None` (sampling OFF unless set, mutually exclusive), `elicitation_handler=None`, `include_instructions=False`, `tools=` (allow-list of tool schemas), `auth`, `verify`, `headers`; defaults for timeouts/retries differ from V1 classes [V E08, C E01] |
| `pydantic_ai.mcp.load_mcp_servers(path)` | 0.0.x .. 1.x | builds servers from a JSON config; `${ENV}` expansion in 2.x loader | replaced by `load_mcp_toolsets` in 2.x [E02] |
| `native_tools.CodeExecutionTool(files=None)` (1.x/0.7+: `builtin_tools.CodeExecutionTool`) | >=0.7.0 | model runs code in the PROVIDER sandbox (Anthropic, OpenAI Responses, Google, Bedrock Nova 2.0, xAI); low host risk, but uploaded `files` and output are model-controlled | no config knobs beyond `files`; enabled only when passed in `builtin_tools=` (<2.0) or `capabilities=[NativeTool(...)]` (2.x) [V E09] |
| `native_tools.WebSearchTool(search_context_size='medium', allowed_domains, blocked_domains, max_uses, external_web_access, user_location)` | >=0.7.0 (some knobs 1.x/2.x [U per field]) | external content in, no host risk | restricting settings: `allowed_domains`, `blocked_domains`, `max_uses`, `external_web_access=False`; defaults None (unrestricted) [V E09] |
| `UrlContextTool` (1.x) -> `native_tools.WebFetchTool` (2.x) | 0.8 .. 1.x / >=2.0.0 | provider fetches model-chosen URLs | 2.x: `allowed_domains`, `blocked_domains`, `max_uses` all default None [V E09, C E01] |
| `native_tools.MCPServerTool(url, authorization_token=None, allowed_tools=None, headers=None)` (also in 1.20 as `MCPServerTool`) | >=1.x (present 1.20.0) [V E09] | provider calls a remote MCP server; no round trip to the app, so no local approval | `allowed_tools=None` = all tools exposed |
| `native_tools.ComputerTool`, `MemoryTool`, `FileSearchTool`, `ImageGenerationTool`, `XSearchTool`, `AdvisorTool` | `MemoryTool`/`ImageGenerationTool` 1.20+; `ComputerTool`, `FileSearchTool`, `XSearchTool`, `AdvisorTool` in 2.79 [V presence] | computer use drives a GUI; memory writes persist | no approval field on native tools [V E09] |
| `common_tools.web_fetch.web_fetch_tool(max_content_length=50_000, allow_local_urls=False, max_download_bytes=..., allowed_domains=None)` | 2.0.0+ | SSRF: model controls the URL | private/local IPs and cloud metadata blocked by default via `_ssrf.safe_download`; `allowed_domains=None` = any public host; docstring: "The model controls the URL, so use `allowed_domains` when these include credentials" [V E10] |
| `capabilities.WebFetch(local=...)`, `WebSearch(local=...)` | >=2.0.0 | V2: native-only by default, local fallback is opt-in (`WebFetch(local=True)`, `WebSearch(local='duckduckgo')`) | in V1 they silently fell back to a local implementation [C E01] |
| `capabilities.LocalWorkspace(working_dir, read_only=False, authority='operator')` | present in 2.79, absent in 2.0.0 [V] | host subprocesses and filesystem; docstring: "This isolates nothing" | `read_only=False` default; shell/file tools themselves live in the separate Harness package [U] |
| `Agent.to_cli`, `to_web`-style UIs (`pydantic_ai.ui.*`, `Agent.to_a2a`, `to_ag_ui` removed in 2.0 [C E01]) | various | exposing the agent over a network | not audited [U] |

## 4. Approval, human-in-the-loop and limits

Approval (deferred tools), >=1.0.0 [E06]:
- `@agent.tool(requires_approval=True)` / `Tool(..., requires_approval=True)` /
  `FunctionToolset(requires_approval=...)`. Default `False` everywhere. Not present before 1.0.0.
- Raising `pydantic_ai.exceptions.ApprovalRequired` inside a tool, or wrapping a toolset in
  `toolsets.ApprovalRequiredToolset(wrapped, approval_required_func=lambda ctx, td, args: True)`
  (default predicate approves everything; it skips the check when `ctx.tool_call_approved`).
- Flow: the run ends with `DeferredToolRequests(calls=[...], approvals=[...])`; `output_type`
  MUST include it or the run raises `UserError` ("A deferred tool call was present, but
  `DeferredToolRequests` is not among output types") [V E06]. The app resumes with
  `agent.run(..., message_history=..., deferred_tool_results=DeferredToolResults(approvals={id: True | ToolApproved(override_args=...) | ToolDenied(...)}))`.
  `ToolApproved.override_args` lets the approver change arguments.
- `CallDeferred` exception and `ExternalToolset` give externally executed tools (`calls`).
- 2.x extras: `capabilities.deferred_tool_handler`, `request_input` capabilities [U semantics].
- Native/provider tools and MCP toolsets have NO per-call approval of their own unless wrapped
  in `ApprovalRequiredToolset` (local MCP toolsets are toolsets, so wrappable) [V E09].

Limits:
- `pydantic_ai.usage.UsageLimits(request_limit=50, tool_calls_limit=None, input_tokens_limit=None,
  output_tokens_limit=None, total_tokens_limit=None)`; pass as `usage_limits=` to `run`, `run_sync`,
  `run_stream`, `iter`. `request_limit=50` is the default since 0.0.55 (so a run is capped at
  50 model requests even with no limits passed) [V E07]. `tool_calls_limit` added by 1.0.0, default
  None (unlimited). Raises `UsageLimitExceeded`. Disabled by `request_limit=None` [V]. Renames:
  `request_tokens_limit` / `response_tokens_limit` -> `input_tokens_limit` / `output_tokens_limit`
  (deprecated 1.0.0, removed 2.0) [E07].
- Retries: `Agent(retries=1)` default through 1.x (`output_retries=None` = `retries`); in 2.x `retries`
  is `int | AgentRetries | None` with `{'tools': N, 'output': N}`, per-key default 1 [V E03].
  Per-tool `retries=` / `max_retries=` default = agent's. Unlimited retry is not possible by default.
- `end_strategy`: `'early'` default through 1.x (function tools requested alongside a final output
  tool are skipped); `'graceful'` default in 2.x (they run) [V E03, C E01].
- 2.x: `Agent(tool_timeout=None, max_concurrency=None)`; per-tool `timeout=` (default None = no timeout) [V E03].
- MCP: `timeout=5`, `read_timeout=300` (V1 classes), `max_retries=1` [V E08].
- Human oversight alternatives: `prepare=` / `prepare_tools` (filter tools per step), `process_tool_call`
  on MCP servers (wrap or deny a call), `Agent.override(...)`, hooks capability (2.x).

## 5. Removed or renamed APIs

| Old | New | Version |
|---|---|---|
| `Agent(result_type=)`, `result_tool_name`, `result_tool_description`, `result_retries` | `output_type`, (tool name/desc via `ToolOutput`), `output_retries` | deprecated 0.1.0, removed 0.6.0 [E04] |
| `result.data`, `get_data()`, `result_validator` | `result.output`, `get_output()`, `output_validator` | deprecated 0.1.0, removed 0.6.0 [E04] |
| `all_messages(result_tool_return_content=)` | `output_tool_return_content=` | deprecated 0.1.0 [E04] |
| `MCPServerHTTP` | `MCPServerSSE` | deprecated 0.4.0 [E08] |
| `Agent(mcp_servers=)`, `run_mcp_servers()` | `toolsets=`, `async with agent:` | deprecated 0.7.0; V2 removes [E03, C E01] |
| `pydantic_ai.usage.Usage` | `RunUsage` / `RequestUsage` | deprecated 1.0.0, ImportError in 2.x [E02] |
| `request_tokens`, `response_tokens` | `input_tokens`, `output_tokens` | deprecated 1.0.0 [E07] |
| `pydantic_ai.output.DeferredToolCalls` (`.tool_calls`) | `pydantic_ai.tools.DeferredToolRequests` (`.calls`) | ImportError in 2.x [E02] |
| `toolsets.external.DeferredToolset` | `ExternalToolset` | 2.0.0 [C E01] |
| `MCPServerStdio`, `MCPServerSSE`, `MCPServerStreamableHTTP`, `MCPServerHTTP`, `FastMCPToolset`, `load_mcp_servers` | `MCPToolset`, `load_mcp_toolsets` | 2.0.0 (ImportError) [E02] |
| `pydantic_ai.builtin_tools`, `AgentBuiltinTool`, `Agent(builtin_tools=)`, `builtin=` | `pydantic_ai.native_tools`, `AgentNativeTool`, `Agent(capabilities=[NativeTool(...)])`, `native=` | 2.0.0 [C E01] |
| `UrlContextTool` | `WebFetchTool` | 2.0.0 [C E01] |
| `BuiltinToolCallPart/ReturnPart` | `NativeToolCallPart/ReturnPart` | 2.0.0 [C E01] |
| `Agent(prepare_tools=, history_processors=, event_stream_handler=, instrument=)` | capabilities `PrepareTools`, `ProcessHistory`, `ProcessEventStream`, `Instrumentation` | 2.0.0 [C E01] |
| `Agent(output_retries=, tool_retries=)` | `Agent(retries={'output': N, 'tools': N})` | 2.0.0 [C E01] |
| `Agent.sequential_tool_calls()` | `Agent.parallel_tool_call_execution_mode('sequential')` | 2.0.0 [C E01] |
| `Agent.to_a2a`, `to_ag_ui`, `pydantic_ai.ag_ui` | `fasta2a...agent_to_a2a`, `pydantic_ai.ui.ag_ui.AGUIAdapter` | 2.0.0 [C E01] |
| `OpenAIModel`, `OpenAIModelSettings` | `OpenAIChatModel`, `OpenAIChatModelSettings` | ImportError in 2.x [E02] |
| `ext.aci.tool_from_aci`, `ACIToolset` | `Tool.from_schema` | removed 2.0.0 [C E01] |
| `Agent('gpt-5')` (no provider prefix) | `Agent('openai:gpt-5')` | 2.0.0 raises `UserError` [C E01] |
| `FunctionToolset.tool()` on a context-free callable | `tool_plain()` | 2.0.0 [C E01] |
| `result.usage()`, `stream.get()`, `StreamedRunResult.stream` | `result.usage` property, `stream.response`, `stream_output` | 2.0.0 [C E01] |
| `agent.run_stream_events()` as async iterator | `async with agent.run_stream_events(...)` | 2.0.0 [C E01] |
| A `prepare` callback returning `None` (stripped all tools) | must return `[]`; `None` raises `TypeError` | 2.0.0 [C E01] |
| `MCP(url=...)` capability ran remotely by default | local by default; `native=True` for remote | 2.0.0 [C E01] |

Behavior changes with no rename, 1.x to 2.x [C E01]: `end_strategy` default `early` to `graceful`;
`sequential=True` is a per-tool barrier; `WebSearch`/`WebFetch` capabilities native-only unless `local=`.

## 6. Framework-specific rules worth adding

1. `@agent.tool` / `tool_plain` / `Tool` / `FunctionToolset.tool*` function whose non-ctx params
   reach a shell, filesystem, SQL, HTTP, `eval` sink: flag tainted param (all versions).
2. Tool with a dangerous sink and no `requires_approval=True` (>=1.0.0), no `ApprovalRequiredToolset`,
   no `ApprovalRequired` raise: flag "no human approval" (low/medium; default is False).
3. `requires_approval=True` set but `DeferredToolRequests` missing from `output_type` on that agent:
   run raises `UserError`; approval never reaches a human (>=1.0.0).
4. `ToolApproved(override_args=...)` / `DeferredToolResults(approvals=...)` built from model or
   request data rather than a real human decision: flag (>=1.0.0).
5. `MCPServerStdio(command=<non-literal>)` or `MCPToolset(<non-literal script/URL>)`: command/URL from
   tainted data (0.0.55+).
6. `MCPServerStdio(env=os.environ)` (and `MCPToolset` stdio with full env): leaks secrets to the
   subprocess; default `env=None` does not inherit (0.0.55 .. 1.x).
7. MCP server/toolset without `process_tool_call`, `tool_prefix` or an allow-list and no
   `ApprovalRequiredToolset` wrapper: remote tools run unreviewed (>=0.0.55; V2 `tools=` allow-list).
8. `allow_sampling=True` (the default) on `MCPServerStdio/SSE/StreamableHTTP`: the MCP server can
   drive the app's model (0.0.55 .. 1.x). `MCPToolset(sampling_model=...)` opts in (>=2.0).
9. `UsageLimits(request_limit=None)` and no other limits, or no `usage_limits=` combined with
   `retries` raised high: unbounded spend. Default `request_limit=50` already caps requests (>=0.0.55).
10. No `tool_calls_limit` on an agent with expensive or write tools (>=1.0.0): informational.
11. `Agent(builtin_tools=[CodeExecutionTool()])` / `capabilities=[NativeTool(CodeExecutionTool())]`:
    note provider-hosted code execution; if `files=` is fed from untrusted input flag it (>=0.7.0).
12. `WebSearchTool()` / `WebFetchTool()` / `UrlContextTool()` without `allowed_domains`/`max_uses`:
    external-content source; combine with write tools = injection chain (>=0.7.0 / 2.0.0).
13. `web_fetch_tool(allow_local_urls=True)` or `allowed_domains=None` with credentials in headers:
    SSRF (2.0.0+).
14. `native_tools.MCPServerTool(authorization_token=..., allowed_tools=None)`: provider-side remote
    MCP, bypasses local approval (>=1.x).
15. Removed names are import errors in 2.x: `MCPServerStdio` etc., `Usage`, `OpenAIModel`,
    `DeferredToolCalls`, `builtin_tools`: an app importing them requires `pydantic-ai<2`; the
    analyzer should resolve both name sets (section 5), else the app disappears from analysis.
16. `result.data` (<0.6.0) is the same source as `result.output` (>=0.1.0): taint both.

## 7. YAML sketch

```yaml
types:
  - {ctor: pydantic_ai.Agent, type: pydantic_ai.Agent, versions: ">=0.0.6"}
sources:
  - id: pai.run-output-new
    versions: ">=0.1.0"
    calls: [pydantic_ai.Agent.run, pydantic_ai.Agent.run_sync, pydantic_ai.Agent.iter]
    taint: {attrs: [output], kind: llm-output}
  - id: pai.run-data-old
    versions: ">=0.0.6,<0.6.0"
    calls: [pydantic_ai.Agent.run, pydantic_ai.Agent.run_sync]
    taint: {attrs: [data], kind: llm-output}
  - id: pai.stream
    versions: ">=0.0.6"
    calls: [pydantic_ai.Agent.run_stream]
    taint: {methods: [stream_output, stream_text, get_output, stream], kind: llm-output}
tool_decorators:
  - {id: pai.tool, versions: ">=0.0.6", calls: [pydantic_ai.Agent.tool, pydantic_ai.Agent.tool_plain, pydantic_ai.toolsets.FunctionToolset.tool, pydantic_ai.toolsets.FunctionToolset.tool_plain], params: model-controlled, skip_first_if: RunContext, approval_kw: requires_approval, approval_default: false, approval_since: "1.0.0"}
  - {id: pai.Tool, versions: ">=0.0.6", class: pydantic_ai.Tool, fn_arg: function, params: model-controlled, approval_kw: requires_approval, approval_since: "1.0.0"}
capability_tools:
  - {id: pai.mcp-stdio, versions: ">=0.0.55,<2.0.0", class: pydantic_ai.mcp.MCPServerStdio, capability: mcp-stdio, sink_kw: [command, args], env_kw: env, env_inherit_default: false, sampling_kw: allow_sampling, sampling_default: true}
  - {id: pai.mcp-http, versions: ">=0.0.55,<2.0.0", classes: [pydantic_ai.mcp.MCPServerSSE, pydantic_ai.mcp.MCPServerStreamableHTTP, pydantic_ai.mcp.MCPServerHTTP], capability: remote-mcp, sampling_kw: allow_sampling, sampling_default: true}
  - {id: pai.mcp-toolset, versions: ">=2.0.0", class: pydantic_ai.mcp.MCPToolset, capability: mcp, sampling_kw: [sampling_model, sampling_handler], sampling_default: false, allowlist_kw: tools}
  - {id: pai.code-exec, versions: ">=0.7.0,<2.0.0", class: pydantic_ai.builtin_tools.CodeExecutionTool, capability: hosted-code-exec}
  - {id: pai.code-exec, versions: ">=2.0.0", class: pydantic_ai.native_tools.CodeExecutionTool, capability: hosted-code-exec}
  - {id: pai.web-search, versions: ">=0.7.0,<2.0.0", class: pydantic_ai.builtin_tools.WebSearchTool, capability: hosted, taint_in: web, restrict_kw: [allowed_domains, blocked_domains, max_uses]}
  - {id: pai.web-search, versions: ">=2.0.0", class: pydantic_ai.native_tools.WebSearchTool, capability: hosted, taint_in: web, restrict_kw: [allowed_domains, blocked_domains, max_uses]}
  - {id: pai.web-fetch, versions: ">=2.0.0", classes: [pydantic_ai.native_tools.WebFetchTool], capability: hosted-fetch, taint_in: web, restrict_kw: [allowed_domains, blocked_domains, max_uses]}
  - {id: pai.url-context, versions: ">=0.8.0,<2.0.0", class: pydantic_ai.builtin_tools.UrlContextTool, capability: hosted-fetch, taint_in: web}
  - {id: pai.mcp-native, versions: ">=1.20.0", class: pydantic_ai.native_tools.MCPServerTool, capability: remote-mcp, approval_kw: null}
  - {id: pai.local-web-fetch, versions: ">=2.0.0", call: pydantic_ai.common_tools.web_fetch.web_fetch_tool, capability: ssrf, unsafe_kw: {allow_local_urls: true}, guard_kw: allowed_domains}
  - {id: pai.local-workspace, versions: ">2.0.0", class: pydantic_ai.capabilities.LocalWorkspace, capability: shell+fs, guard_kw: read_only}
approval:
  - {id: pai.approval-toolset, versions: ">=1.0.0", class: pydantic_ai.toolsets.ApprovalRequiredToolset}
  - {id: pai.deferred-output, versions: ">=1.0.0", type: pydantic_ai.DeferredToolRequests, must_be_in: output_type}
limits:
  - {id: pai.usage-limits, versions: ">=0.0.55", class: pydantic_ai.usage.UsageLimits, kws: {request_limit: {default: 50, can_disable: true}, tool_calls_limit: {default: null, since: "1.0.0"}}, passed_as: usage_limits, calls: [pydantic_ai.Agent.run, pydantic_ai.Agent.run_sync, pydantic_ai.Agent.run_stream, pydantic_ai.Agent.iter]}
  - {id: pai.retries, versions: ">=0.0.6", class: pydantic_ai.Agent, kw: retries, default: 1}
  - {id: pai.end-strategy, versions: ">=0.0.6,<2.0.0", class: pydantic_ai.Agent, kw: end_strategy, default: early}
  - {id: pai.end-strategy, versions: ">=2.0.0", class: pydantic_ai.Agent, kw: end_strategy, default: graceful}
removed:
  - {id: pai.result-type, versions: ">=0.6.0", paths: [pydantic_ai.Agent.result_type], replacement: output_type}
  - {id: pai.mcp-classes, versions: ">=2.0.0", paths: [pydantic_ai.mcp.MCPServerStdio, pydantic_ai.mcp.MCPServerSSE, pydantic_ai.mcp.MCPServerStreamableHTTP], replacement: pydantic_ai.mcp.MCPToolset}
  - {id: pai.usage-cls, versions: ">=2.0.0", paths: [pydantic_ai.usage.Usage], replacement: pydantic_ai.usage.RunUsage}
  - {id: pai.builtin-tools-mod, versions: ">=2.0.0", paths: [pydantic_ai.builtin_tools], replacement: pydantic_ai.native_tools}
dependency_pairs:
  - {pydantic-ai: ">=0.0.6", pydantic-ai-slim: "same version"}
```

## 8. Open items [U]

- Intermediate boundaries not bisected (0.4.x/0.5.x for `toolsets`, 1.0.x to 1.20 for `MemoryTool`, `ImageGenerationTool`, `MCPServerTool`, 2.0 to 2.79 for `LocalWorkspace`, `FileSearchTool`, `ComputerTool`).
- `MCPToolset` stdio env inheritance and `${ENV}` expansion in `load_mcp_toolsets` read only partly.
- `output_type` function-tool naming, `pydantic-graph`, `pydantic_ai.ui.*`, `durable_exec` (Temporal/DBOS/Prefect), A2A, hooks and `deferred_tool_handler` capabilities not audited.
- Harness package (`pydantic-ai-harness`: Shell, FileSystem, Coder, Permissions) is separate and not read.
