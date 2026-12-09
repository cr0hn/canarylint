# Security model: OpenAI Agents SDK and openai Python SDK (versioned)

Scope: static analysis of agent APPLICATIONS (their own source), not the SDKs.
Method: `pip download --no-deps` of `openai-agents==0.26.2`, `openai==3.65.0` and
`openai==0.28.1`, reading source; changelogs `docs/release.md` of
openai-agents-python and `CHANGELOG.md` of openai-python (both fetched 2026-12-07).
Tags: [V] read in source, [C] from changelog only, [U] not verified. Raw excerpts: the raw excerpts (not published).
Companion docs: `research-agent-frameworks.md` section 1, `research-direct-sdk.md`.

Sources:
- S1 https://github.com/openai/openai-agents-python (`src/agents/*`, wheel 0.26.2)
- S2 https://github.com/openai/openai-agents-python/blob/main/docs/release.md
- S3 https://github.com/openai/openai-python (wheel 3.65.0, `src/openai/*`)
- S4 https://github.com/openai/openai-python/blob/main/CHANGELOG.md
- S5 openai 0.28.1 wheel (`openai/api_resources/*`)

## 0. Version map

| Package | Module | Eras |
|---|---|---|
| `openai` | `openai` | 0.x legacy (<=0.28.1), 1.x (1.0.0 Nov 2023 .. 1.109.x), 2.x (2.0.0 2025-09-30), 3.x (3.0.0 2026-08-12, HTTPX2; current 3.65.0) |
| `openai-agents` | `agents` | 0.1 .. 0.26.2 (pre-1.0; every minor may break) |

Pairing [V METADATA, C S2]: agents 0.1 needs `openai>=1.87`, 0.2-0.3 `openai<2`, 0.4-0.20 `openai<3,>=2.x`, 0.26.2 `openai<4,>=3.0.0`; agents >=0.4.0 drops 1.x; >=0.21.0 needs `openai>=3,<4` (HTTPX2). So an app on agents 0.4..0.20 uses openai 2.x, and
agents >=0.21 uses 3.x. An app with `openai<2` cannot use agents >=0.4.

## 1. Tool definitions and model-controlled parameters

Everything the model sends as tool arguments is attacker-influenced (prompt
injection). Parameters of the tool function are tainted unless the tool is
read-only on non-sensitive data.

### 1.1 openai-agents (`agents`)

| Qualified path | Versions | Notes |
|---|---|---|
| `agents.function_tool` (decorator, also `agents.tool.function_tool`) | all (0.1+) | Every parameter (except a leading `RunContextWrapper`/`ToolContext`) is model-controlled; schema from type hints, `strict_mode=True` default [V tool.py:2640+] |
| `agents.decorators.tool` | >=0.19.0 | Alias of `function_tool` [C S2 0.19; V decorators.py] |
| `agents.FunctionTool` / `agents.tool.FunctionTool` | all | `on_invoke_tool(ctx, args_json: str)`: arg string is raw model JSON; `params_json_schema`, `strict_json_schema=True` [V tool.py:468] |
| `Agent.as_tool(...)` | >=0.1 | Nested agent exposed as a tool; its `input` is model-controlled; own `needs_approval` (default False) [V agent.py] |
| `Agent(handoffs=[...])`, `agents.handoff(...)` | all | Handoff is a model-callable tool `transfer_to_<agent>`; `input_type` validates model args [V handoffs/__init__.py] |
| `Agent(mcp_servers=[...])` with `agents.mcp.MCPServerStdio / MCPServerSse / MCPServerStreamableHttp` | all | Local/remote MCP tools run in the app process; the stdio `command` spawns a subprocess. Tool args model-controlled [V mcp/server.py] |
| `agents.HostedMCPTool(tool_config={"type":"mcp","server_url"/"connector_id":...,"require_approval":...})` | all | Executed by OpenAI, no round trip to the app; approval is in `tool_config["require_approval"]` and `on_approval_request` [V tool.py:1177] |
| `agents.LocalShellTool(executor=fn)` | all; docs say "will be deprecated in favor of ShellTool" | Model supplies shell command; **no `needs_approval` field** [V tool.py:1316]; executor runs on the host |
| `agents.ShellTool(executor=..., needs_approval=False, on_approval=None, environment=...)` | >=0.6.0 (`needs_approval` >=0.8.0) [V bisect] | Model supplies command; approval default False; hosted environment forbids approval [V tool.py:1512-1558] |
| `agents.ApplyPatchTool(editor=ApplyPatchEditor, needs_approval=False)` | >=0.6.0 (`needs_approval` >=0.8.0) [V bisect] | Model supplies file path + unified diff; writes via the app's editor; approval default False [V tool.py:1567] |
| `agents.ComputerTool(computer=..., on_safety_check=None)` | all | Model drives a GUI/browser; **no `needs_approval`**; if `on_safety_check` is absent, pending safety checks are left unacknowledged and execution continues with a warning [V tool.py:927-945] |
| `agents.CodeInterpreterTool(tool_config)` | all | Hosted sandbox (OpenAI container); low local risk [V tool.py:1208] |
| `agents.FileSearchTool(vector_store_ids=..)`, `agents.WebSearchTool()` | all | Hosted; web results are an injection source (untrusted content) [V tool.py:834,872] |
| `agents.ImageGenerationTool`, `agents.CustomTool` (`needs_approval=False`) | `CustomTool` >=0.14.0 [V bisect]; ImageGenerationTool [U exact] | `CustomTool` is a free-form-input tool, model text goes straight to the handler [V tool.py:1605] |
| `agents.ProgrammaticToolCallingTool` | >=0.19.0 | Model writes JavaScript that orchestrates tools; `allowed_callers` restricts which tools are reachable [C S2 0.19; V tool.py:1677] |
| `agents.sandbox.SandboxAgent`, `Manifest(extra_path_grants=...)` | >=0.14.0 (beta) [V bisect] | Host path grants must come from trusted config, never from model output [C S2 0.17] |

Note: the aliases `agents.web_search`, `file_search`, `code_interpreter` in
`python.yaml:388` are not exported classes in 0.26.2; the classes are
`WebSearchTool`, `FileSearchTool`, `CodeInterpreterTool` [V tool.py]. Check the
spec against `agents/__init__.py` (the current YAML entry may never match).

### 1.2 openai SDK

| Qualified path | Versions | Model-controlled / dangerous |
|---|---|---|
| `client.chat.completions.create(tools=[{"type":"function","function":{...}}])` | >=1.0 | Tool schema is app-controlled; `message.tool_calls[i].function.arguments` (JSON string) is model-controlled, app dispatches itself |
| `client.chat.completions.create(functions=[...], function_call=...)` | >=1.0, deprecated (still typed in 3.65 [V completions.py:100]) | Legacy; `message.function_call.arguments` model-controlled |
| `client.responses.create(tools=[...])` | >=1.66.0 (3.65 [V]; absent in 1.65.0) | Flat tool dicts; hosted types `web_search`, `file_search`, `code_interpreter`, `computer`/`computer_use_preview`, `mcp` (`require_approval`), `shell`, `local_shell`, `image_generation`; `function_call` output items carry model args [V responses.py, S3 types] |
| `client.beta.assistants.create(tools=[code_interpreter, file_search, function])`, `client.beta.threads.runs.submit_tool_outputs*` | 1.x..3.65, **deprecated** ("Assistants API is deprecated in favor of the Responses API" [V beta/threads/runs/runs.py:96]) | Required-action tool calls model-controlled |
| `client.realtime.connect(model=...)`, `client.beta.realtime` | `beta.realtime` 1.x; GA `client.realtime` in 2.x/3.x [V resources/realtime; U exact] | Session `tools`, function-call events model-controlled; `client.realtime.client_secrets` mints ephemeral keys (do not leak the long-lived key to browsers) |
| `openai.ChatCompletion.create(...)`, `openai.Completion.create` | 0.x only (<=0.28.1) | Same sources/params as chat; `functions=` is the tool mechanism |

## 2. Sources (untrusted data entering the program)

Model output is untrusted (prompt injection can steer it); treat as taint source
`llm-output`.

| Source | Versions | Taint |
|---|---|---|
| `agents.Runner.run / run_sync / run_streamed(...)` result `.final_output` (also `result.final_output_as(cls)`, `.new_items`, `.last_agent`) | all; `run_streamed` returns `RunResultStreaming` (same attribute) [V result.py:389,486,687] | `final_output` is `str` or the `output_type` instance; structured output narrows shape, not content |
| `Runner.run(..., input=)` / `Agent(instructions=callable)` | all | Sink side: user input and tool outputs flow into the prompt (indirect injection) |
| `client.chat.completions.create(...)` -> `.choices[i].message.content`, `.message.tool_calls[*].function.arguments`, `.message.parsed` (`.parse()`), streaming `chunk.choices[i].delta.*` | >=1.0 | content = LLM text; arguments = JSON text chosen by the model |
| `client.responses.create(...)` -> `.output_text`, `.output[*]` (message / `function_call` `.arguments` / `mcp_call` / `computer_call`), `.output_parsed` (`responses.parse`) | >=1.66.0 | same |
| `client.beta.threads.messages.list(...)`, `runs.create_and_poll(...)` | 1.x..3.65 (deprecated) | assistant text, `required_action.submit_tool_outputs.tool_calls` |
| `openai.ChatCompletion.create(...)["choices"][0]["message"]["content"]` | 0.x | dict-style access; also `.acreate` (async) |
| `openai.Completion.create(...)["choices"][0]["text"]` | 0.x | text completions |
| Realtime server events (`response.output_text.delta`, `response.function_call_arguments.done`) | realtime | same |
| Hosted-tool results (`WebSearchTool`, `FileSearchTool`, MCP outputs) | all | third-party content, strongest injection source |

## 3. Approval, limits and guardrails (defaults per version)

### 3.1 Agents SDK

| Control | Default | Versions / notes |
|---|---|---|
| `Runner.run*(max_turns=)` | `DEFAULT_MAX_TURNS = 10` [V run_config.py:45]; raises `MaxTurnsExceeded` | `max_turns=None` disables the limit since 0.16.0 [C S2 0.16; V run.py:289 `int \| None`]. `Agent.as_tool(max_turns=)` exists too |
| `function_tool(needs_approval=False)` | False; bool or `async (ctx, params, call_id) -> bool` [V tool.py:773]; `ShellTool/ApplyPatchTool/CustomTool.needs_approval` False | `needs_approval` and HITL (`RunState.approve/reject`) exist since 0.8.0; absent in 0.1..0.7 [V bisect]; callable policies fail closed |
| `HostedMCPTool` approval | `require_approval` absent -> server default (OpenAI asks for approval unless `"never"`); `on_approval_request` auto-approves if provided | `"never"` in `tool_config` is the danger knob |
| Local MCP `MCPServer*(require_approval=None)` | None -> normalized to `False` (never ask) [V mcp/server.py:749]; accepts `"always"/"never"`, dict, per-tool lists, callable | no approval for local MCP tools by default |
| `tool_use_behavior` | `"run_llm_again"`; `"stop_on_first_tool"` and `StopAtTools` end the run and return raw tool output as `final_output` (skips the model, and agent-level output guardrails see tool output) | all |
| `reset_tool_choice` | True | all |
| Input guardrails (`Agent.input_guardrails`, `RunConfig.input_guardrails`) | none; run only for the FIRST agent of a run; `run_in_parallel=True` default means the model may execute before the tripwire fires [V guardrail.py:100] | all; `run_in_parallel` since 0.6.0 [V bisect] |
| Output guardrails | none; run only for the LAST agent | all; 0.22.0 fixes replay for terminal function tool output blocked by output guardrail [C] |
| Tool guardrails (`tool_input_guardrails`, `tool_output_guardrails`) on `FunctionTool` | none; apply only to `function_tool`/`FunctionTool`, NOT to hosted tools, shell, computer, handoffs [V tool.py:527; tool_guardrails.py] | >=0.4.0 [V bisect] |
| Handoffs | `nest_handoff_history=False` in 0.26.2 (0.6.0 made nesting default, 0.7.0 made it opt-in); `input_filter=None`; `is_enabled=True` | [C S2 0.6, 0.7] |
| `FunctionTool.timeout_seconds` | `None` (no timeout), `timeout_behavior="error_as_result"` [V tool.py:528-531] | sync tools run in `asyncio.to_thread` since 0.8.0 [C] |
| Tool error handling | `failure_error_function=default_tool_error_function`: exception text goes back to the model, run continues | MCP tool failures also model-visible since 0.8.0 (fail-fast via `mcp_config={"failure_error_function": None}`) [C S2 0.8] |
| Local MCP client | `client_session_timeout_seconds` (library default 5 s), `max_retry_attempts=0`, `cache_tools_list=False` [V mcp/server.py:899-903] | |
| Model refusal | raises `ModelRefusalError` since 0.15.0; `error_handlers={"model_refusal": fn}` [C S2 0.15] | before: empty `final_output` |
| Model retries / usage cap | no usage budget object; Runner retry policies opt-in (>=0.19/0.20); client-level retries from openai | no token/cost limit exists |
| Tracing | on by default; `trace_include_sensitive_data` default True (env `OPENAI_AGENTS_TRACE_INCLUDE_SENSITIVE_DATA`, `RunConfig(tracing_disabled=False)`) [V run_config.py:53,414,421] | prompts/tool IO leave the process to OpenAI tracing unless disabled |
| Default model | `gpt-5.6-luna` (>=0.20.0), `gpt-5.4-mini` (0.16..0.19), `gpt-4.1` (<0.16) [C S2]; `OPENAI_DEFAULT_MODEL` overrides | reasoning.effort default "none" for GPT-5.1/5.2 since 0.7.0 |

### 3.2 openai SDK

| Control | Default | Versions |
|---|---|---|
| `OpenAI(timeout=...)` / `AsyncOpenAI` | `DEFAULT_TIMEOUT = Timeout(600, connect=5.0)` [V _constants.py:7] | 1.x, 2.x, 3.x (httpx -> httpx2 in 3.0) |
| `OpenAI(max_retries=...)` | `DEFAULT_MAX_RETRIES = 2` [V _constants.py:8, _client.py:299]; `.with_options(max_retries=, timeout=)` per call | >=1.0 |
| 0.x `openai.ChatCompletion.create(request_timeout=...)` | `request_timeout` absent -> `TIMEOUT_SECS = 600`; `MAX_CONNECTION_RETRIES = 2` is a urllib3 connection-retry adapter only [V api_requestor.py:36,38,613]; `MAX_TIMEOUT = 20` in `engine_api_resource.py:12` caps the `timeout` param (server-side engine timeout), not the HTTP timeout | <=0.28.1 |
| `max_tokens` / `max_completion_tokens` (chat), `max_output_tokens`, `max_tool_calls` (Responses) | unset = model maximum [V responses.py:142-143] | `max_completion_tokens` for o-series, `max_tokens` deprecated on chat |
| `tool_choice`, `parallel_tool_calls` | auto, True | all |
| `store` (Responses) | omitted `store` = stored (docstring: "Defaults to true when omitted", kept >=30 days) [V responses.py:689]; `previous_response_id` chains server-side state | >=1.66.0 |
| `api_key=`, `base_url=`, `organization=` | env `OPENAI_API_KEY` etc.; hardcoded key literal is a finding | all; 0.x module globals `openai.api_key`, `openai.api_base` |

## 4. Dangerous defaults and knobs (beyond section 6)

- Local MCP `MCPServerStdio(params={"command": ...})` with `require_approval` unset: all tools run unapproved (None -> False).
- `FunctionTool(strict_json_schema=False)` / `function_tool(strict_mode=False)`: model args not schema-strict.
- Tracing on with `trace_include_sensitive_data=True` (the default) sends prompts and tool IO to OpenAI.
- `Agent(instructions=f"...{user_input}")` with untrusted data; `SandboxAgent` `Manifest(extra_path_grants=...)` from non-constant values.
- openai: `base_url` from user input (SSRF/key exfiltration); `http_client=httpx.Client(verify=False)`; `eval`/`exec`/`subprocess` on `choices[0].message.content` / `.output_text`; `globals()[tool_call.function.name](**json.loads(arguments))`; Responses `tools=[{"type":"mcp","require_approval":"never"}]`; Realtime long-lived key in browser-bound code.
- 0.x only: `openai.api_key = "sk-..."` module global, `openai.api_base` override, `functions=` dispatch without allowlist.

## 5. Removed / renamed APIs

| Change | Version | Source |
|---|---|---|
| `openai.ChatCompletion`, `Completion`, `Embedding`, `Edit`, `File`, `Audio`, `Image`, `Model`, `Engine`, `FineTune(ing)Job`, `Moderation`, `Deployment`, `Customer`, `ErrorObject` module-level API removed; stub raises `APIRemovedInV1` | openai 1.0.0 (>=1.0) | [V lib/_old_api.py:1-60] |
| `openai.api_key=`/`api_base=` module globals replaced by client ctor (`OpenAI(api_key=, base_url=)`); `openai migrate` CLI | 1.0.0 | [V _old_api.py text] |
| Response objects dict-style (`resp["choices"]`) -> attribute style (`resp.choices`) (pydantic models) | 1.0.0 | [V S3 types] |
| `functions=`/`function_call=` superseded by `tools=`/`tool_choice=` (still accepted, deprecated) | 1.x | [V completions.py:100] |
| Responses `function_call_output.output` now string or content-parts array | 2.0.0 (2025-09-30) | [V S4] |
| HTTPX2 default client, `httpx` no longer installed; `http_client=` must be httpx2 | 3.0.0 (2026-08-12) | [V S4; _constants.py] |
| Assistants API (`client.beta.threads.runs.*`, `beta.assistants.*`) marked `@deprecated` in favor of Responses (the dates in assistants.py are MODEL shutdown dates, not an API sunset) | 3.x | [V beta/threads/runs/runs.py:96] |
| agents: `openai` 1.x unsupported | agents 0.4.0 | [C S2] |
| agents: Python 3.9 dropped; `Agent.as_tool` return narrowed to `FunctionTool` | agents 0.9.0 | [C S2] |
| agents: handoff history nesting: default on (0.6.0) then opt-in (0.7.0) | 0.6.0 / 0.7.0 | [C S2] |
| agents: sync `FunctionTool` runs in worker thread; local MCP failures model-visible | 0.8.0 | [C S2] |
| agents: refusals raise `ModelRefusalError` | 0.15.0 | [C S2] |
| agents: `max_turns=None` allowed | 0.16.0 | [C S2] |
| agents: `agents.decorators` module and `@tool` alias | 0.19.0 | [C S2, V decorators.py] |
| agents: requires `openai>=3,<4`; `OpenAIProvider(openai_client=, organization=/project=)` now `UserError` | 0.21.0 / 0.22.0 | [C S2] |
| agents: `LocalShellTool` documented as to-be-deprecated for `ShellTool` | present in 0.26.2 | [V tool.py:1513] |
| agents: `ComputerTool.name` stays `computer_use_preview` (GA alias `computer` only for tracing) | 0.26.2 | [V tool.py:950+] |

## 6. Framework-specific rule candidates (one line each)

1. `agents.ShellTool` / `LocalShellTool` executor that reaches `subprocess` with `shell=True` or an unvalidated model string: critical.
2. `agents.ShellTool(needs_approval=False)` or default, any `executor=`: no human gate on command execution.
3. `agents.ApplyPatchTool(editor=...)` with `needs_approval` False/unset: unreviewed file writes by the model.
4. `agents.ComputerTool(...)` without `on_safety_check` (or one that always returns True): safety checks ignored.
5. `@function_tool` wrapping fs/subprocess/network/DB sinks with no `needs_approval` (default False): capability without approval.
6. `Runner.run*(max_turns=None)` (>=0.16.0) or `max_turns` literal above a threshold (e.g. 50): runaway loop.
7. No `max_turns` and no limit on `Agent.as_tool`/handoff cycles (mutually recursive handoffs): default 10 applies per run, nested `as_tool` runs have their own counter.
8. `Agent(...)` with tools/handoffs but empty `input_guardrails` and no `RunConfig(input_guardrails=...)`: no input screening; note guardrails run only on the first agent.
9. `tool_use_behavior="stop_on_first_tool"`/`StopAtTools` returning raw tool output as `final_output`.
10. `HostedMCPTool(tool_config={..., "require_approval": "never"})` or `on_approval_request` that auto-approves.
11. `MCPServerStdio/Sse/StreamableHttp(...)` without `require_approval`, especially with a non-literal `command`/`url`.
12. `Runner.run*(...).final_output` flowing to `eval`/`exec`/`subprocess`/SQL/HTML (`llm-output` taint source).
13. `function_tool(strict_mode=False)` / `FunctionTool(strict_json_schema=False)`: weakens argument validation.
14. `RunConfig(tracing_disabled=False, trace_include_sensitive_data=True)` (defaults) in apps handling PII: add as low-severity info only when PII sources exist.
15. `Agent.as_tool(...)` without `needs_approval` wrapping a privileged sub-agent (it inherits no approval from its tools).
16. openai >=1: `OpenAI(timeout=None)` / `max_retries` over a threshold; missing `max_tokens`/`max_output_tokens` on user-driven calls.
17. openai: `base_url=`/`api_key=` literal or user-controlled; `http_client` with `verify=False`.
18. openai 0.x: any `openai.ChatCompletion.create`/`Completion.create` use: unmaintained legacy, no timeout or retry control; flag as "deprecated-api" with the migration note.
19. openai: `tool_calls[*].function.arguments` or Responses `function_call.arguments` fed to dispatch by name from an unrestricted table.
20. openai Assistants (`client.beta.assistants|threads`): deprecated API; flag for Responses migration; `code_interpreter`/`file_search` tools declared there are hosted.
21. Realtime: long-lived `OPENAI_API_KEY` in client-delivered code; use `client.realtime.client_secrets`.

## 7. Spec sketch (`versions:` ranges are PEP 440 specifiers on the distribution)

```yaml
packages:
  openai-agents: {module: agents}
  openai: {module: openai}

sources:
  - id: openai-agents.run-final-output
    versions: {openai-agents: ">=0.1"}
    calls: [agents.Runner.run, agents.Runner.run_sync, agents.Runner.run_streamed]
    taint: {attrs: [final_output, new_items], methods: [final_output_as], kind: llm-output}
  - id: openai.chat-completions
    versions: {openai: ">=1.0"}
    calls: [openai.OpenAI.chat.completions.create, openai.AsyncOpenAI.chat.completions.create, openai.OpenAI.chat.completions.parse]
    taint: {paths: ["choices[*].message.content", "choices[*].message.tool_calls[*].function.arguments", "choices[*].message.parsed"], kind: llm-output}
  - id: openai.responses
    versions: {openai: ">=1.66"}
    calls: [openai.OpenAI.responses.create, openai.AsyncOpenAI.responses.create, openai.OpenAI.responses.parse]
    taint: {attrs: [output_text, output, output_parsed], kind: llm-output}
  - id: openai-legacy.chat-completion
    versions: {openai: "<1.0"}
    calls: [openai.ChatCompletion.create, openai.ChatCompletion.acreate, openai.Completion.create]
    taint: {subscripts: ["choices.*.message.content", "choices.*.text"], kind: llm-output}

tool_decorators:
  - {id: openai-agents.function-tool, versions: {openai-agents: ">=0.1"}, calls: [agents.function_tool, agents.tool.function_tool], params: model-controlled, approval_kw: needs_approval, approval_default: false, approval_since: "0.8.0"}
  - {id: openai-agents.tool-alias, versions: {openai-agents: ">=0.19"}, calls: [agents.decorators.tool], same_as: openai-agents.function-tool}

capability_tools:   # instantiated objects that grant capability
  - {id: oa.shell, versions: {openai-agents: ">=0.6"}, class: agents.ShellTool, capability: shell, approval_kw: needs_approval, approval_since: "0.8.0", approval_default: false, sink_kw: executor}
  - {id: oa.local-shell, versions: {openai-agents: ">=0.1"}, class: agents.LocalShellTool, capability: shell, approval_kw: null, sink_kw: executor}
  - {id: oa.apply-patch, versions: {openai-agents: ">=0.6"}, class: agents.ApplyPatchTool, capability: fs-write, approval_kw: needs_approval, approval_default: false, sink_kw: editor}
  - {id: oa.computer, versions: {openai-agents: ">=0.1"}, class: agents.ComputerTool, capability: gui-control, approval_kw: null, guard_kw: on_safety_check}
  - {id: oa.hosted-mcp, versions: {openai-agents: ">=0.1"}, class: agents.HostedMCPTool, capability: remote-mcp, approval_path: "tool_config.require_approval", unsafe_value: never}
  - {id: oa.mcp-local, versions: {openai-agents: ">=0.1"}, classes: [agents.mcp.MCPServerStdio, agents.mcp.MCPServerSse, agents.mcp.MCPServerStreamableHttp], capability: mcp, approval_kw: require_approval, approval_default: false, approval_since: "0.8.0"}
  - {id: oa.hosted, versions: {openai-agents: ">=0.1"}, classes: [agents.WebSearchTool, agents.FileSearchTool, agents.CodeInterpreterTool], capability: hosted, taint_in: web}
  - {id: oa.ptc, versions: {openai-agents: ">=0.19"}, class: agents.ProgrammaticToolCallingTool, capability: code-orchestration}

limits:
  - {id: oa.max-turns, versions: {openai-agents: ">=0.1,<0.16"}, calls: [agents.Runner.run, agents.Runner.run_sync, agents.Runner.run_streamed], kw: max_turns, default: 10, can_disable: false}
  - {id: oa.max-turns, versions: {openai-agents: ">=0.16"}, same_calls: true, kw: max_turns, default: 10, can_disable: true, disable_value: null}
  - {id: oa.guardrails, versions: {openai-agents: ">=0.1"}, class: agents.Agent, kws: [input_guardrails, output_guardrails], default: []}
  - {id: oa.tool-behavior, versions: {openai-agents: ">=0.1"}, class: agents.Agent, kw: tool_use_behavior, default: run_llm_again, risky: [stop_on_first_tool, StopAtTools]}
  - {id: openai.client-limits, versions: {openai: ">=1.0"}, ctors: [openai.OpenAI, openai.AsyncOpenAI, openai.AzureOpenAI], kws: {timeout: {default: "600s/connect 5s"}, max_retries: {default: 2}}}
  - {id: openai-legacy.limits, versions: {openai: "<1.0"}, calls: [openai.ChatCompletion.create], kws: {request_timeout: {default: library}}}

removed:
  - {id: openai.module-level-api, versions: {openai: ">=1.0"}, paths: [openai.ChatCompletion, openai.Completion, openai.Embedding, openai.Image, openai.File], status: removed, note: "raises APIRemovedInV1; run `openai migrate`"}
  - {id: openai.assistants, versions: {openai: ">=1.0"}, paths: [openai.OpenAI.beta.assistants, openai.OpenAI.beta.threads], status: deprecated, replacement: responses}
  - {id: oa.local-shell, versions: {openai-agents: ">=0.26"}, status: deprecated, replacement: agents.ShellTool}

dependency_pairs:
  - {openai-agents: ">=0.4,<0.21", openai: ">=2,<3"}
  - {openai-agents: ">=0.21", openai: ">=3,<4"}
```

## 8. Open items [U]

- Introduction version of `ImageGenerationTool`, `Agent.as_tool`, `ProgrammaticToolCallingTool` (>=0.19 per changelog only); bisect covered 0.1..0.8, 0.13..0.16, 0.26.2 (not 0.9..0.12 individually).
- openai 1.x `client.beta.realtime` / GA `client.realtime` boundary version not pinned.
- `python.yaml:388` lists `agents.web_search/file_search/code_interpreter` functions; 0.26.2 exports classes `WebSearchTool`, `FileSearchTool`, `CodeInterpreterTool`.
- Realtime (`agents.realtime.RealtimeAgent`, openai `client.realtime`) only mapped at module level, not source-audited.
