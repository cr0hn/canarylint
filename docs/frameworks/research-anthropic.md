# Anthropic Python Surfaces: Claude Agent SDK, Anthropic SDK, Managed Agents

Research for agentcanary framework recognition. Verified 2026-12-07 by downloading the wheels
into an isolated directory and reading their source (never imported or executed).

- `claude-agent-sdk` **0.2.190** (wheel `claude_agent_sdk-0.2.190-py3-none-macosx_11_0_arm64.whl`; the wheel bundles the Claude Code CLI binary under `_bundled/`).
- `anthropic` **2.17.0** (`anthropic/_version.py`).

Tags: **[Verified: file:line]** = read in the package source (paths relative to the package root:
`claude_agent_sdk/` or `anthropic/`); **[Verified: URL]** = read in official docs; **[Unverified]** = not confirmed.
Existing model for format: `research-direct-sdk.md` (plain `Anthropic` client facts are also there).

---

## 1. Claude Agent SDK (`claude_agent_sdk`)

Spawns the Claude Code CLI as a subprocess; the agent loop, built-in tools and permission engine live in the CLI, not in Python.

### 1.1 Entry points

- `from claude_agent_sdk import query, ClaudeSDKClient, ClaudeAgentOptions, tool, create_sdk_mcp_server` [Verified: `__init__.py` defines `tool` at :277 and `create_sdk_mcp_server` at :517; `query` in `query.py:11`; `ClaudeSDKClient` in `client.py:26`].
- `query(*, prompt: str | AsyncIterable[dict], options: ClaudeAgentOptions | None = None, transport=None) -> AsyncIterator[Message]` (async generator, one-shot) [Verified: `query.py:11-16`]. Keyword-only.
- `ClaudeSDKClient(options=...)`: async context manager (`__aenter__/__aexit__`, `client.py:623-628`). Methods: `connect`, `query(prompt)` (:272), `receive_messages()` (:260), `receive_response()` (:566, stops after `ResultMessage`), `interrupt`, `set_permission_mode(mode)` (:314), `set_model`, `rewind_files`, `reconnect_mcp_server`, `toggle_mcp_server`, `stop_task`, `get_mcp_status`, `get_context_usage`, `disconnect` [Verified: `client.py`].

### 1.2 `ClaudeAgentOptions` (dataclass, `types.py:2430`)

| Field | Type / default | Meaning for analysis |
|---|---|---|
| `tools` | `list[str] \| {"type":"preset","preset":"claude_code"} \| None` | Base set of built-in tools. `[]` disables all built-ins. The preset enables all default (dangerous) tools. [Verified: types.py:2433-2442] |
| `allowed_tools` | `list[str]`, `[]` | Auto-approved without prompt (NOT a restriction). Entries: `"Read"`, `"Bash(ls:*)"`, `"mcp__server__tool"`. A bare name (or `Name()` / `Name(*)`) approves the whole tool. [Verified: types.py:2444-2453, 2300-2312] |
| `disallowed_tools` | `list[str]`, `[]` | Deny rules; bare name removes the tool from the model context; deny wins even in `bypassPermissions` and over hook allows. Globs `"*"`, `"mcp__*"` accepted in deny. [Verified: types.py:2522-2527; URL https://code.claude.com/docs/en/agent-sdk/permissions] |
| `permission_mode` | `"default" \| "acceptEdits" \| "plan" \| "bypassPermissions" \| "dontAsk" \| "auto"`, `None` | [Verified: types.py:25-26, 2484-2493] |
| `can_use_tool` | `Callable[[str, dict, ToolPermissionContext], Awaitable[PermissionResultAllow \| PermissionResultDeny]]` | Replaces the interactive prompt; NOT called for tools approved by allow rules or `acceptEdits`/`bypassPermissions`. [Verified: types.py:318-321, 2618-2635] |
| `hooks` | `dict[HookEvent, list[HookMatcher]] \| None` | Events: `PreToolUse, PostToolUse, PostToolUseFailure, UserPromptSubmit, Stop, SubagentStop, PreCompact, Notification, SubagentStart, PermissionRequest`. [Verified: types.py:324-335] |
| `max_turns` | `int \| None` (None = unlimited) | "Maximum number of conversation turns". [Verified: types.py:2509-2513] |
| `max_budget_usd` | `float \| None` (None = unlimited) | Stops with `error_max_budget_usd` result. [Verified: types.py:2515-2520] |
| `mcp_servers` | `dict[str, McpServerConfig] \| str \| Path` | See 1.5. `strict_mcp_config: bool` ignores all other MCP config. [Verified: types.py:2469-2482] |
| `system_prompt` | `str \| {"type":"preset","preset":"claude_code","append":..} \| SystemPromptCustom \| SystemPromptFile \| None` | [Verified: types.py:2455-2467] |
| `cwd` | `str \| Path \| None` | Working dir of the CLI/tools. [Verified: types.py:2555] |
| `add_dirs` | `list[str \| Path]` | Extra directories the agent can access beyond `cwd`. [Verified: types.py:2578-2582] |
| `env` | `dict[str, str]` | Merged over the parent env for the subprocess. [Verified: types.py:2584-2599] |
| `setting_sources` | `list["user"\|"project"\|"local"] \| None` | `None` loads ALL filesystem settings (incl. project `.claude/settings.json`, which can carry hooks and allow rules); `[]` = isolation. [Verified: types.py:2760-2771] |
| `sandbox` | `SandboxSettings` TypedDict | `enabled`, `autoAllowBashIfSandboxed` (default True), `excludedCommands`, `allowUnsandboxedCommands` (default True), `network`, `enableWeakerNestedSandbox`. Default is sandbox OFF. [Verified: types.py:1192-1240] |
| `agents` | `dict[str, AgentDefinition]` | Subagents with own `tools`, `disallowedTools`, `maxTurns`, `permissionMode`, `mcpServers`. [Verified: types.py:108-125] |
| `permission_prompt_tool_name` | `str \| None` | Routes permission requests to an MCP tool (an approval mechanism). [Verified: types.py:2548-2553] |
| `model`, `fallback_model`, `skills`, `plugins`, `extra_args`, `settings`, `user`, `resume`, `continue_conversation` | | `extra_args` can inject raw CLI flags (e.g. `dangerously-skip-permissions`) [Unverified: flag effect not checked in source]. |

`AgentDefinition` fields are camelCase (`disallowedTools`, `maxTurns`, `permissionMode`, `mcpServers`) [Verified: types.py:108-125].
No timeout option exists on `ClaudeAgentOptions` for the whole run [Verified: grep of types.py; only `HookMatcher.timeout` (types.py:893, default 60 s) and MCP load timeouts].

### 1.3 Permission evaluation (what is actually unsafe)

Order: hooks -> deny rules -> ask rules -> permission mode -> allow rules -> `can_use_tool`. [Verified: URL https://code.claude.com/docs/en/agent-sdk/permissions]

- `permission_mode="bypassPermissions"`: approves every call that reaches the mode step; `allowed_tools` does NOT constrain it; `can_use_tool` is shadowed; only deny rules, ask rules, hooks and a few "no mode auto-approves" actions still apply. The SDK itself emits `CanUseToolShadowedWarning` for this and for `allowed_tools` entries naming a whole tool [Verified: types.py:2320-2345; URL above].
- `acceptEdits`: auto-approves Edit/Write/NotebookEdit and `mkdir/touch/rm/rmdir/mv/cp/sed` inside cwd/`add_dirs` [Verified: URL above].
- `dontAsk`: denies instead of prompting (safe headless mode, pair with `allowed_tools`). `auto`: a classifier approves/denies. `plan`: no execution [Verified: types.py:2484-2493; URL].
- Subagents inherit `acceptEdits`/`auto`/`bypassPermissions` from the main session (the CLI never applies a subagent's own `"bypassPermissions"` value, v2.1.267+) [Verified: URL].
- `can_use_tool` defaults: if neither callback nor allow rule resolves a call in non-interactive runs, it is denied (CLI >= 2.1.302) [Verified: URL].
- A `PreToolUse` hook returning allow also skips `can_use_tool`; hook `on_failure` defaults to "continue" (a crashing hook = no decision); `"block"` makes it fail closed [Verified: types.py:880-905, 2618-2635].

### 1.4 Hooks

`HookMatcher(matcher: str | None, hooks: list[HookCallback], timeout: float | None, on_failure: "continue"|"block"|None)` [Verified: types.py:880-905]. `matcher` is a regex-ish tool-name string such as `"Bash"` or `"Write|MultiEdit|Edit"`. Registered as `ClaudeAgentOptions(hooks={"PreToolUse": [HookMatcher(matcher="Bash", hooks=[fn])]})`. Hook callbacks receive typed inputs (`PreToolUseHookInput` types.py:388, etc.) and return a dict (decision `{}` = no opinion).

### 1.5 `@tool` and in-process MCP

- `@tool(name, description, input_schema, annotations=None)` decorating an `async def handler(args: dict) -> dict`; returns `SdkMcpTool` [Verified: `__init__.py:267-300`]. `input_schema` is a dict `{"text": str}`, a TypedDict class, or a JSON Schema dict. **The handler's `args` are model-controlled.** Result shape `{"content": [{"type":"text","text":...}], "is_error": bool}` [Verified: `__init__.py:471-516`].
- `create_sdk_mcp_server(name, version="1.0.0", tools=None) -> McpSdkServerConfig` (`{"type":"sdk","name":..,"instance":..}`) [Verified: `__init__.py:517-545`]. Pass as `mcp_servers={"calc": server}`; tool names exposed to the model are `mcp__<server>__<tool>`, which must be listed in `allowed_tools` to be auto-approved.
- External MCP configs: `McpStdioServerConfig {type?:"stdio", command, args?, env?}`, `McpSSEServerConfig {type:"sse", url, headers?}`, `McpHttpServerConfig {type:"http", url, headers?}` [Verified: types.py:908-935].

### 1.6 Output message types (dataclasses, `types.py`)

- `AssistantMessage(content: list[ContentBlock], model, error, usage, stop_reason, ...)` (:1439). `ContentBlock` = `TextBlock(text)` (:1245) | `ThinkingBlock(thinking, signature)` | `ToolUseBlock(id, name, input: dict)` (:1260, **`input` = model-controlled tool args**) | `ToolResultBlock(tool_use_id, content, is_error)` [Verified].
- `ResultMessage(subtype, is_error, num_turns, session_id, total_cost_usd, result: str | None, structured_output, permission_denials, errors, terminal_reason, ...)` (:1766). `.result` is the final model text; `terminal_reason` includes `"max_turns"` [Verified: types.py:1766-1814].
- Also `UserMessage`, `SystemMessage`, `StreamEvent`, `RateLimitEvent`. Typical read pattern: `async for msg in query(...): if isinstance(msg, AssistantMessage): for b in msg.content: if isinstance(b, TextBlock): b.text` [Verified: URL https://code.claude.com/docs/en/agent-sdk/permissions examples use `hasattr(message, "result")`].

### 1.7 Built-in tools of Claude Code (names used in `allowed_tools`, matchers, hooks)

`Bash`, `Write`, `Edit`, `MultiEdit`, `NotebookEdit` (writers), `Read`, `Glob`, `Grep` (readers), `WebFetch`, `WebSearch` (network), `Agent` (subagents), `Skill`, `AskUserQuestion` [Verified: names appear in docs/types: types.py:2440, 2450, 904; URL]. Dangerous: `Bash` (arbitrary command; "read-only" Bash commands run without approval in default mode), `Write/Edit/NotebookEdit` (path rules are `Edit(path)`; `Write(path)` deny rules match nothing), `WebFetch` (exfiltration / prompt injection ingress) [Verified: URL]. Complete tool list [Unverified: not enumerated from the bundled binary].

---

## 2. Anthropic SDK tool runner (`anthropic` 2.17.0)

- `client.beta.messages.tool_runner(*, max_tokens: int, messages, model, tools: Iterable[BetaRunnableTool | BetaRunnableToolset | BetaToolUnionParam], max_iterations: int | Omit = omit, stream: Literal[True] | Omit, run_tools_eagerly: bool = False, system, tool_choice, thinking, mcp_servers, timeout, ...)` -> `BetaToolRunner` (sync) / `BetaStreamingToolRunner` [Verified: `resources/beta/messages/messages.py:1720-1757, 1760-1789`]. Async client: `BetaAsyncToolRunner`, `BetaAsyncStreamingToolRunner` [Verified: `lib/tools/__init__.py:1-27`].
- **`max_iterations`**: "How many replies the loop asks for at most. **There is no limit by default.**" Stop check: `self._max_iterations is not None and self._iteration_count >= self._max_iterations` [Verified: `lib/tools/_beta_runner.py:944, 556`]. Disabling value: omitted / `None`.
- Tool decorators: `from anthropic import beta_tool, beta_async_tool` (also in `anthropic.lib.tools`); usable bare (`@beta_tool`) or with options `name, description, input_schema, defer_loading, cache_control, allowed_callers, eager_input_streaming, input_examples, strict` [Verified: `lib/tools/_beta_functions.py:350-404, 480-`; `lib/tools/__init__.py`]. The schema is derived from the function signature/docstring; **the function's parameters are model-controlled**. `ToolError` can be raised to return an error result [Verified: `_beta_functions.py` ToolError]; unhandled exceptions become `is_error: True` results [Verified: `_beta_runner.py:840-860`].
- **Result reading**: iterate the runner (`for message in runner:` yields `ParsedBetaMessage` per model reply, `_beta_runner.py:641-644`); `runner.until_done()` returns the final message (:760); `runner.generate_tool_call_response()` builds the tool_result user message (:770). Final text: `message.content[i].text` for text blocks; `message.stop_reason`.
- No approval, permission or confirmation hook exists on the runner: every registered tool executes automatically [Verified: no such parameter in signature above]. The only control point is the tool body itself.
- `timeout` per request on `tool_runner` follows 3.x semantics below.

---

## 3. Anthropic SDK clients

### 3.1 Classes and import paths

| Class | Import | Source |
|---|---|---|
| `Anthropic`, `AsyncAnthropic` | `from anthropic import Anthropic, AsyncAnthropic` | `_client.py:128, 539` |
| `AnthropicBedrock`, `AsyncAnthropicBedrock` | `from anthropic import AnthropicBedrock, AsyncAnthropicBedrock` (also `anthropic.lib.bedrock`) | `lib/bedrock/_client.py:151, 333`; `lib/bedrock/__init__.py:1` |
| `AnthropicVertex`, `AsyncAnthropicVertex` | `from anthropic import AnthropicVertex, AsyncAnthropicVertex` (also `anthropic.lib.vertex`) | `lib/vertex/_client.py:54, 220` |
| `AnthropicFoundry`, `AsyncAnthropicFoundry` | `from anthropic import ...` | `lib/foundry.py:93, 305`; `__init__.py:195` |
| `AnthropicAWS`, `AsyncAnthropicAWS` (new) | `from anthropic import ...` | `lib/aws/_client.py:24, 249`; `__init__.py:191` |
| `AnthropicBedrockMantle`, `AsyncAnthropicBedrockMantle` | `anthropic.lib.bedrock` | `lib/bedrock/__init__.py:3-4` |

Bedrock and Vertex are re-exported at top level via `from .lib.vertex import *` / `from .lib.bedrock import *` [Verified: `__init__.py:193-194`].

### 3.2 `timeout=` and `max_retries=`

- Constants: `DEFAULT_TIMEOUT = httpx2.Timeout(timeout=10*60, connect=5.0)`, `DEFAULT_MAX_RETRIES = 2`, `INITIAL_RETRY_DELAY=0.5`, `MAX_RETRY_DELAY=8.0` [Verified: `_constants.py:10-15`].
- Constructor (all clients): `timeout: float | Timeout | None | NotGiven = not_given`, `max_retries: int = DEFAULT_MAX_RETRIES` (Bedrock/Vertex identical, `lib/vertex/_client.py:66-67`, `lib/bedrock/_client.py:166-167`). `Anthropic._client.py:151-152`.
- Per-request: every resource method accepts `timeout=`; `client.with_options(timeout=..., max_retries=...)` copies the client (`_client.py:436-438`, `max_retries: int | NotGiven`).
- Disabling: `timeout=None` removes the timeout (httpx convention, `float | Timeout | None` type); `max_retries=0` disables retries [Verified: types above; semantic of `None` = no timeout follows httpx, [Unverified in SDK source]].
- Non-streaming guard: `messages.create` without `stream=True` raises `ValueError("Streaming is required ...")` when `3600*max_tokens/128000 > 600` s (i.e. `max_tokens` > ~21,333) or above a per-model cap [Verified: `_base_client.py:933-945`; used at `resources/messages/messages.py:1252`].
- Retries apply to 408/409/429/5xx and `x-should-retry` header [Verified: `_base_client.py:1008-1021`].
- Auth: `api_key` falls back to `ANTHROPIC_API_KEY`, `auth_token` to `ANTHROPIC_AUTH_TOKEN` [Verified: `_client.py:104-105`]. Bedrock: `aws_access_key`, `aws_secret_key`, `aws_session_token`, `aws_region`, `aws_profile`; Vertex: `region`, `project_id`, `access_token`, `credentials`.

### 3.3 Call surfaces

- `client.messages.create(*, max_tokens, messages, model, system=, tools=, tool_choice=, stream=, timeout=, ...)` (`resources/messages/messages.py:97+`); `client.messages.stream(...)` returns a context manager (`:1314`); `client.beta.messages.create/stream/tool_runner` (`resources/beta/messages/messages.py:126+, 2006`).
- No agent-loop limit on `create`: loops are user code. `max_tokens` is required.
- **Model output**: returned `Message.content: list[ContentBlock]`; `TextBlock.text: str` (`types/text_block.py:19`); `ToolUseBlock.input: Dict[str, object]` (`types/tool_use_block.py:21`, **model-controlled tool args**, plus `.id`, `.name`); `Message.stop_reason` in `end_turn | max_tokens | stop_sequence | tool_use | pause_turn | refusal | model_context_window_exceeded` (`types/stop_reason.py:5-7`). Streaming: `with client.messages.stream(...) as s: s.text_stream`, `s.get_final_message()` [Unverified: stream helper attribute names not read].
- Beta equivalents use `Beta*` types (`BetaMessage`, `BetaToolUseBlock`).

---

## 4. Managed Agents (hosted; beta, header `managed-agents-2026-04-01`)

Present in the SDK as `client.beta.agents`, `client.beta.sessions`, `client.beta.environments`, `client.beta.vaults`, `client.beta.memory_stores` (`resources/beta/`) [Verified: directory listing]. The SDK sets the beta header automatically [Verified: URL https://platform.claude.com/docs/en/managed-agents/overview].

- `client.beta.agents.create(*, model, name, description=, mcp_servers=, metadata=, multiagent=, skills=, system=, tools=, execution_identity=, ...)` [Verified: `resources/beta/agents/agents.py:69-90`]. `mcp_servers`: `BetaManagedAgentsURLMCPServerParams` (max 20; each must be referenced by an `mcp_toolset`). `tools` max 256.
- `tools` union (`types/beta/agent_create_params.py:96`):
  - `{"type": "agent_toolset_20260401", "configs": [...per-tool bash/edit/read/write/glob/grep/web_fetch/web_search...], "default_config": {"enabled": bool, "permission_policy": {...}}}` (built-in sandbox tools).
  - `{"type": "mcp_toolset", "mcp_server_name": ..., "configs": [...], "default_config": ...}`.
  - `{"type": "custom", "name", "description", "input_schema"}`: executed by the client; the agent emits `agent.custom_tool_use` and the session goes idle until the client sends a `user.custom_tool_result` event. Input = model-controlled.
- **Permission policy** values: `{"type": "always_allow"}` (auto-approved), `{"type": "always_ask"}` (needs confirmation), `{"type": "auto"}` [Verified: `types/beta/beta_managed_agents_always_{allow,ask}_policy_param.py`, `..._auto_policy_param.py`]. `enabled` defaults to true. Confirmation event: `{"type": "user.tool_confirmation", "result": "allow"|"deny", "tool_use_id", "deny_message"}` answering an `agent.tool_use` / `agent.mcp_tool_use` event [Verified: `types/beta/sessions/beta_managed_agents_user_tool_confirmation_event_params.py:12-28`]. Event type string for confirmation [Unverified: literal `user.tool_confirmation`; class name verified, literal not read].
- **Limits**: `client.beta.sessions.create(*, agent, environment_id, budget=, initial_events=, metadata=, resources=, title=, vault_ids=)`; `budget={"type": "limit", "max_list_cost": <monetary amount>}` = hard spend ceiling [Verified: `resources/beta/sessions/sessions.py:91-110`; `types/beta/beta_managed_agents_budget_limit_param.py`]. No `max_turns` parameter on agents or sessions [Verified: grep, no match]. Omitted `budget` = unlimited.
- Environment: `client.beta.environments.create(...)` with `{"type": "cloud", "networking": ...}` (`unrestricted` vs `limited` with `allow_package_managers`) [Verified: `types/beta/beta_cloud_config_params.py:23-32`; exact union values for networking [Unverified]].
- Events: `client.beta.sessions.events.send(...)`, `.stream(...)`, `.list(...)` (`resources/beta/sessions/events.py:165, 233, 60`). Event types read: `agent.message`, `agent.tool_use`, `agent.mcp_tool_use`, `agent.custom_tool_use`, `user.message`, `user.interrupt` [Verified: filenames in `types/beta/sessions/`]. Model text is in `agent.message` content blocks [content shape Unverified].
- Client-side runner for sessions: `SessionToolRunner` in `lib/tools/_beta_session_runner.py` (runs custom tool calls against a local registry) [Verified: file header].
- Works on Bedrock/Vertex-hosted variants too (the SDK Bedrock client mentions "managed agents APIs" URL) [Verified: `lib/bedrock/_client.py:164`].

---

## 5. Proposed recognition for agentcanary

### 5.1 Claude Agent SDK

- **Sources (model output)**: `async for m in query(...)` / `client.receive_response()` / `receive_messages()`; `AssistantMessage.content[*]` -> `TextBlock.text`, `ThinkingBlock.thinking`; `ResultMessage.result`/`.structured_output`; `ToolUseBlock.input` (model-controlled data headed at a tool). Treat `message.result` after `hasattr` checks as a source as well.
- **Tool params**: handler argument of `@tool(...)`-decorated `async def` (and every key read from it) is model-controlled; also `can_use_tool(tool_name, input_data, ctx)` second arg and hook `tool_input` of `PreToolUseHookInput`.
- **Approval signals**: `can_use_tool=` set; `PreToolUse` hook registered; `permission_prompt_tool_name`; `permission_mode` in `default`/`plan`/`dontAsk` = safe; **unsafe**: `"bypassPermissions"`, `"acceptEdits"` (writes), `"auto"` (model-judged, weaker). Unsafe allow lists: `allowed_tools` containing `"Bash"`, `"Bash(*)"`, `"Write"`, `"Edit"`, `"WebFetch"`, or `"mcp__<server>__<tool>"` of a dangerous tool; `tools={"type":"preset","preset":"claude_code"}` or `tools` omitted (all built-ins).
- **Limits**: `max_turns` (disabling = omitted/None), `max_budget_usd` (omitted/None), `AgentDefinition.maxTurns`; no global timeout; `HookMatcher.timeout` only for hooks. Sandbox: `sandbox.enabled` absent/False with Bash allowed; `allowUnsandboxedCommands` True (default); `excludedCommands` non-empty.
- **Guardrails**: `disallowed_tools` (e.g. `["Bash"]`, `"Bash(rm *)"`), `PreToolUse` hook deny, `HookMatcher.on_failure="block"` (fail-closed), `setting_sources=[]` (isolation), `skills=[]`.
- **MCP**: `mcp_servers` values with `type` `stdio` (command execution), `sse`/`http` (remote URL; flag non-HTTPS or `headers` with literal secrets), `sdk` via `create_sdk_mcp_server`; `strict_mcp_config` False means project `.mcp.json` also loads.
- **Hooks**: `hooks={...}` keys and `HookMatcher.matcher`.

Candidate rules:
1. `permission_mode="bypassPermissions"` (or `extra_args` with `dangerously-skip-permissions`) without a `PreToolUse` hook and without `disallowed_tools`.
2. `can_use_tool` set together with `bypassPermissions` or whole-tool `allowed_tools`: callback never runs (the SDK itself warns).
3. `allowed_tools=["Read"]` believed to be a restriction while `permission_mode` is `bypassPermissions` (allow list is not a restriction).
4. `allowed_tools` containing `Bash`/`Write`/`Edit`/`WebFetch` (whole-tool) with no `disallowed_tools` deny patterns.
5. Built-in tools left default (`tools` unset) on an agent that ingests untrusted text (WebFetch + Bash lethal combo).
6. No `max_turns` and no `max_budget_usd` on `query()`/`ClaudeSDKClient` (unbounded loop and cost).
7. `setting_sources` unset with `cwd` from user input (project settings can add hooks and allow rules).
8. `@tool` handler passing `args[...]` to `subprocess`, `open`, SQL, HTTP (model-controlled input to a sink).
9. Stdio MCP server `command` built from variables; remote MCP `url` over `http://`.
10. `HookMatcher` without `on_failure="block"` on a security hook (a raising hook fails open).
11. `AssistantMessage` text / `ResultMessage.result` flowing into sinks without validation.

### 5.2 Anthropic SDK tool runner

- Source: items yielded by iterating the runner, `until_done()` result `.content[i].text`.
- Tool params: every parameter of a `@beta_tool` / `@beta_async_tool` function.
- Limits: `max_iterations=` (omitted = unlimited); per-request `timeout=`.
- No approval concept: every runnable tool is auto-executed; treat the tool body as the control point.
- Rules: (a) `tool_runner(...)` without `max_iterations`; (b) `@beta_tool` function with a dangerous sink (shell, file write, network, SQL) and no validation of its parameters; (c) tool list including dangerous tools with no confirmation inside the body.

### 5.3 Anthropic SDK clients

- Constructors: `Anthropic`, `AsyncAnthropic`, `AnthropicBedrock`, `AsyncAnthropicBedrock`, `AnthropicVertex`, `AsyncAnthropicVertex`, `AnthropicFoundry`, `AnthropicAWS` (+ Async); the `.beta` namespace variants.
- Model calls: `X.messages.create/stream`, `X.beta.messages.create/stream/tool_runner` (chain from any such client, including via `with_options`).
- Sources: `r.content[i].text`, `r.content[0].text`, `stop_reason`; `block.input` for `tool_use` blocks (also checked via `block.type == "tool_use"` / `isinstance(block, ToolUseBlock)`).
- Timeout: `timeout=None` disables; constructor or call-level; `max_retries=0` disables retries; default 600 s / 2 retries.
- Rules: `timeout=None` on a client or call; `max_retries` very large; hand-written loop calling `messages.create` with `tools=` and no iteration bound; `tool_use` `.input` executed without validation; `messages.create` without `stream=True` and `max_tokens` above the guard (runtime `ValueError`).

### 5.4 Managed Agents

- Calls: `client.beta.agents.create`, `client.beta.sessions.create`, `client.beta.sessions.events.send/stream`, `client.beta.environments.create`.
- Tool params: `{"type":"custom"}` tools' client-side handlers (input from `agent.custom_tool_use`); MCP toolsets.
- Approval: `permission_policy` `always_ask` (safe) vs `always_allow` / `auto` (unsafe for write/bash/web tools); handler that answers `user.tool_confirmation` with `"allow"` unconditionally.
- Limits: `sessions.create(budget=...)` absent = unlimited; no max-turns knob.
- Rules: `agent_toolset_20260401` with `default_config.permission_policy.type == "always_allow"` plus `bash` enabled; session without `budget`; environment `networking` unrestricted; auto-approve loop on `agent.tool_use` events; remote `mcp_servers` URL without `always_ask`.

### 5.5 Unverified summary

Complete built-in tool list of the bundled CLI; `extra_args` flag effects; streaming helper attribute names; Managed Agents event/content shapes and environment networking literals; `timeout=None` = no timeout (httpx convention only).
