# NVIDIA Python Surfaces Research: NeMo Agent Toolkit, NeMo Guardrails, NIM clients

Research for framework-adapter matching in agentcanary. Format follows `research-direct-sdk.md`.

Method: wheels downloaded with `pip download --no-deps --python-version 3.12 --only-binary=:all:` into an isolated
scratch dir and READ (never imported). Date: 2026-12-07. Tags: [Verified: file:line or URL] = read in the wheel
source; [Unverified] = not confirmed in source. Official docs pages tried via WebFetch mostly returned 404
(docs.nvidia.com paths guessed); only the NeMo-Guardrails README on GitHub was fetched. Source wins over docs here.

Versions verified (PyPI, newest installable on Python 3.12):

| Package | Version | Notes |
|---|---|---|
| `nvidia-nat` | 1.9.0 | Meta package only (48 KB); code lives in `nvidia-nat-core`, `nvidia-nat-langchain`, `nvidia-nat-mcp`, ... all 1.9.0 |
| `nemoguardrails` | 0.25.0 | `LLMRails` deprecated in favour of `Guardrails` |
| `langchain-nvidia-ai-endpoints` | 1.5.0 | |

Python requirement for nvidia-nat: `>=3.11,<3.14` (pip on 3.14 finds no version) [Verified: pip resolver output].

---

## 1. NeMo Agent Toolkit (NAT), import root `nat`

Rename history: AgentIQ / `aiqtoolkit` (`aiq`) became `nvidia-nat` (`nat`). Old `aiq` names are not present in 1.9.0
sources [Unverified for shims; no `aiq` dir in wheels]. A scanner should still treat `aiq.*` imports as the same
surface in old repos.

### 1.1 Architecture: config-first

NAT is YAML-first. A workflow is a pydantic `Config` with sections `functions`, `function_groups`, `middleware`,
`llms`, `embedders`, `memory`, `retrievers`, `authentication`, `workflow`, `general`, `eval`
[Verified: nvidia-nat-core `nat/data_models/config.py:275-320`]. Agents are usually NOT built in Python: a
`workflow: {_type: react_agent, tool_names: [...], llm_name: ...}` block selects a registered agent. Python appears
in (a) custom tools registered with `@register_function`, (b) programmatic running via `load_workflow`.
**Gap note**: agentcanary reads Python only; most NAT agents/limits live in YAML. Recommend a later YAML adapter.

### 1.2 Custom tool / function definition (Python)

```python
class MyToolConfig(FunctionBaseConfig, name="my_tool"):   # name = the YAML `_type`
    description: str = "..."
    llm_name: LLMRef            # optional component refs

@register_function(config_type=MyToolConfig, framework_wrappers=[LLMFrameworkEnum.LANGCHAIN])
async def my_tool(config: MyToolConfig, builder: Builder):
    llm = await builder.get_llm(config.llm_name, wrapper_type=LLMFrameworkEnum.LANGCHAIN)
    async def _inner(query: str) -> str: ...
    yield FunctionInfo.from_fn(_inner, description=config.description)
```

- `register_function(config_type, framework_wrappers=None)` decorator [Verified: nat/cli/register_workflow.py:172].
  Wraps the async-generator builder in `asynccontextmanager`; also `register_function_group` (:266),
  `register_llm_provider`, etc.
- Tool exposure: the registered builder `yield`s `FunctionInfo` (or `FunctionInfo.create(single_fn=..., input_schema=...)`)
  [Verified: nat/builder/function_info.py:293,354,555; example langchain/tools/code_generation_tool.py:39-66].
- **Model-controlled parameters** = parameters of the inner callable yielded (`_inner(query: str)`) or fields of the
  `input_schema` BaseModel passed to `FunctionInfo.from_fn/create` [Verified: function_info.py:555-580]. NOT the
  `Config` fields (those are developer-set from YAML). Important distinction for taint: `config.*` is trusted,
  inner-callable args are model-controlled.
- Description comes from `FunctionInfo.from_fn(description=...)` or config `description`.
- Tool lists in agents: `tool_names: list[FunctionRef | FunctionGroupRef]` (YAML names) [Verified:
  react_agent/register.py:63-65].
- Model calls inside tools go through `builder.get_llm(name, wrapper_type=...)` returning a framework-native client
  (LangChain `ChatNVIDIA` etc.) [Verified: workflow_builder.py:869; langchain/llm.py:199-227]. The LLM provider is
  defined in config (`llms:` section, `_type: nim|openai|...`), so the model class is invisible in Python.

### 1.3 Built-in agents (registered in `nvidia-nat-langchain`)

All `AgentBaseConfig` subclasses; types are YAML `_type` strings [Verified: nat/plugins/langchain/agent/*/register.py].

| `_type` | Limit params (default) | Notes |
|---|---|---|
| `react_agent` | `max_tool_calls=15` (alias `max_iterations`), `parse_agent_response_max_retries=1` (alias `max_retries`), `tool_call_max_retries=1`, `retry_agent_response_parsing_errors=True`, `max_history=15` | register.py:69-82; `use_native_tool_calling=False` default (text-parsed ReAct); `pass_tool_call_errors_to_agent=True`; `raise_on_parsing_failure=True` |
| `tool_calling_agent` | `max_iterations=15`, `handle_tool_errors=True`, `max_history=15`, `max_empty_response_retries=0`, `return_direct: list[FunctionRef] \| None` | register.py:86-100 |
| `rewoo_agent` | `tool_call_max_retries=3` (PositiveInt, ge=1), `raise_tool_call_error=True` | register.py:54; no iteration cap (plan-then-execute) |
| `responses_api_agent` | `max_iterations=15`, `handle_tool_errors` | register.py:51-55 |
| `reasoning_agent`, `auto_memory_wrapper` | wrapper; derives recursion_limit from inner agent's `max_tool_calls`/`max_iterations`/`tool_call_max_retries` | auto_memory_wrapper/register.py:143-186 |

How the cap is enforced: LangGraph `recursion_limit = (max_iterations + 1) * 2`; on `GraphRecursionError` the agent
returns a canned "could not produce a final answer within N" string, no exception [Verified: tool_calling_agent/
register.py:169-186; react_agent/register.py:49,184,273].

**Disabling values**: the fields are plain `int` with NO `ge`/`gt` constraint [Verified: the Field lines above show
no bound]. So there is no "None = unlimited"; an effectively unbounded cap is a huge integer (e.g. 10**6) in
YAML. Zero/negative gives recursion_limit 2/0 (agent fails fast, not unlimited) [Unverified at runtime].
`max_empty_response_retries=0` means recovery disabled (raises RuntimeError). Rule signal: `max_iterations >= N` (large).

### 1.4 LLM provider config (YAML `llms:`), retries and timeouts

- `nim` provider: `NIMModelConfig(LLMBaseConfig, RetryMixin, ..., name="nim")` with `api_key`, `base_url`, `model_name`
  (alias `model`), `max_tokens=300`, `temperature`, `top_p` [Verified: nat/llm/nim_llm.py:27-52].
- `RetryMixin`: `do_auto_retry=True`, `num_retries=5` (gt=0, total attempts), `retry_on_status_codes=[429,500,502,503,504]`
  [Verified: nat/data_models/retry_mixin.py:20-40]. Disabling: `do_auto_retry: false`. Implemented by
  `patch_with_retry` on the framework client [Verified: langchain/llm.py:132-136].
- Per-request timeout lives on some providers (e.g. `timeout=llm_config.timeout` at langchain/llm.py:467,
  `request_timeout` for OCI :306) [Verified]; the NIM config shown has no timeout field (uses ChatNVIDIA default, see 3.).
- **Timeout middleware** for any function/LLM: `TimeoutMiddlewareConfig(name="timeout")`, `timeout: float` with `gt=0`
  [Verified: nat/middleware/timeout/timeout_middleware_config.py:24-31]; other middleware: `cache`,
  `circuit_breaker` (`failure_threshold`, `cooldown_period`, `probe_timeout`), `logging`, `dynamic`.

### 1.5 Approval / human-in-the-loop

- `HITLMiddleware` / `HITLMiddlewareConfig` (`nat.middleware.hitl`): `pre_invoke_prompt` / `post_invoke_prompt`
  (`HumanPrompt`, optional `timeout` gt=0), targeting functions via DynamicMiddlewareConfig [Verified:
  hitl_middleware_config.py:26-45; hitl_middleware.py:29-125].
- It is an ABSTRACT base: subclasses implement `_on_pre_invoke_response` which returns None (proceed), modified args,
  or `InvocationContext(action=InvocationAction.SKIP)` [Verified: hitl_middleware.py:48-66]. No concrete
  "approve tool" middleware ships in core; the approval decision is arbitrary user code. Detect: a middleware class
  subclassing `HITLMiddleware` registered via `@register_middleware` and referenced by name in YAML
  `middleware:` + function `middleware: [...]` [Unverified for the function-side key name].
- Direct prompting from tool code: `Context.get().user_interaction_manager.prompt_user_input(HumanPrompt...)`
  [Verified: nat/builder/user_interaction_manager.py:54]. Raises NotImplementedError if no callback registered
  (:52), i.e. fails closed in headless runs.

### 1.6 Programmatic run APIs

```python
async with load_workflow("config.yml") as session_manager:       # nat.runtime.loader
    async with session_manager.session() as session:
        async with session.run("question") as runner:
            result = await runner.result(to_type=str)           # or runner.result_stream()
```
[Verified: loader.py:97-125 (`load_workflow(config_file, max_concurrency=-1)`, `-1`/`0` = unlimited concurrency);
session.py:458 `SessionManager.session(user_id=..., user_input_callback=...)`, :135 `Session.run`; runner.py:160-258.]
Lower level: `WorkflowBuilder.from_config(config)` / `builder.add_function / add_llm / set_workflow / build()`
[Verified: workflow_builder.py:663,852,759,450,1612] and `load_config(path)` [loader.py:69]. CLI: `nat run`, `nat serve`.
The workflow output of `runner.result()` is the model-derived answer (source of model output).

### 1.7 MCP

Package `nvidia-nat-mcp`:
- Client: YAML `function_groups: x: {_type: mcp_client, server: {transport, url|command,args,env, auth_provider, custom_headers}}`;
  also `per_user_mcp_client`. `MCPServerConfig.transport` in `stdio|sse|streamable-http` (default `streamable-http`)
  [Verified: mcp/client/client_config.py:36-140].
- `tool_call_timeout=timedelta(60s)` (default 60 s), `auth_flow_timeout=300s`, `reconnect_enabled=True`,
  `reconnect_max_attempts=2`, `tool_overrides` (alias/description override) [Verified: client_config.py:100-125].
  Tool names come from the server dynamically; no allow-list field on the client (filter via agent `tool_names`
  referencing the group, or `tool_overrides`) [Unverified whether per-tool filtering exists].
- No-auth remote server: `auth_provider=None` is allowed for sse/streamable-http (auth validated only for presence
  when set) [Verified: client_config.py:62-82]; stdio rejects auth/headers. Auth provider type `mcp_oauth2`
  (auth_provider_config.py:26).
- Server: front end `_type: mcp` (`MCPFrontEndConfig`): `tool_names` (default empty = ALL tools exposed),
  `transport`, `server_auth: OAuth2ResourceServerConfig | None` (None = unauthenticated server) [Verified:
  mcp/server/front_end_config.py:29-60]. Candidate rule: MCP server exposing all tools without `server_auth`.
- Python side: `nat.plugins.mcp` module; `register.py` registers config types. A Python repo normally shows no
  `mcp` call, only YAML.

---

## 2. NeMo Guardrails, import root `nemoguardrails`

### 2.1 Loading config and running

```python
from nemoguardrails import RailsConfig, LLMRails            # or Guardrails (0.25+)
config = RailsConfig.from_path("./config")                  # dir with config.yml, *.co, prompts, actions
config = RailsConfig.from_content(colang_content=..., yaml_content=..., config=dict)
rails = LLMRails(config, llm=None, verbose=False)
out = rails.generate(messages=[{"role": "user", "content": "..."}])          # sync
out = await rails.generate_async(prompt=None, messages=..., options=None, state=None, streaming_handler=None)
```
- `RailsConfig.from_path(config_path: str)` rejects commas/whitespace in path; accepts dir or `.yaml/.yml`
  [Verified: rails/llm/config.py:1512-1530]; `from_content(colang_content=None, yaml_content=None, config=None)` :1553.
- `LLMRails.__init__(config, llm=None, verbose=False)` [Verified: rails/llm/llmrails.py:294]; `generate_async` :992;
  `generate` :1587 (raises RuntimeError if called inside a running event loop); `generate_events`, `stream_async`,
  `register_action(action, name)` :1859.
- **0.25.0 change**: `nemoguardrails.Guardrails(config, llm=None, verbose=False, *, use_iorails=True,
  require_iorails=False)` is the new top-level class with the same `generate / generate_async / stream_async /
  check / check_async / register_action` [Verified: guardrails/guardrails.py:103-290]. `LLMRails` is deprecated
  (removal "no earlier than 0.27.0", README) [Verified: https://github.com/NVIDIA/NeMo-Guardrails README via WebFetch;
  llmrails.py:67 `warn_llmrails_removal`]. Env `NEMO_GUARDRAILS_IORAILS_ENGINE=true` aliases `LLMRails = Guardrails`
  [Verified: nemoguardrails/__init__.py:30-45]. Scanner must match both class names.
- `Guardrails.check(messages, rail_types=None, *, tools=None) -> RailsResult(status: passed|modified|blocked,
  content, rail, reason)` runs rails without generating [Verified: guardrails.py:419-443; options.py:100-114].
  This is the "check only" API: the caller must honour `status == BLOCKED`.
- The main LLM is declared in `config.yml` `models: [{type: main, engine, model, parameters}]`
  [Verified: config.py:112-135]; or passed as `llm=` (deprecated raw LangChain LLM warning, llmrails.py:159).
  So rails engine/model is YAML, not Python.

### 2.2 Attaching rails

In `config.yml`: `rails: {input: {flows: [...], parallel}, output: {flows: [...]}, retrieval, dialog, actions,
tool_call, tool_result, tool_input, tool_output}` [Verified: config.py:360-381, 647-700]. Built-in library flows live
in `nemoguardrails/library/*` (self_check input/output, content_safety, llama_guard, jailbreak_detection,
injection_detection, sensitive_data_detection, regex, topic_safety, tool_safety_check, many third parties)
[Verified: ls library/]. Flow names are free text referencing Colang flows (e.g. `self check input`).
Per-call control: `options={"rails": {"input": True|[names], "output": ..., }}` (`GenerationRailsOptions`, both
default True) [Verified: options.py:220-232]. Disabling at call site: `options={"rails": {"input": False}}`.

### 2.3 What a failing rail does

- Default (`enable_rails_exceptions: false`): a blocked input/output produces the canned bot message
  `"I'm sorry, I can't respond to that."` returned as a NORMAL successful `generate` result: the caller gets text,
  no exception, no flag [Verified: library/self_check/input_check/flows.v1.co:1-12; flows.co:1-8]. Calling code that
  forwards `response["content"]` therefore passes the refusal on, which is safe, but code that expects the model
  answer cannot distinguish blocked from allowed unless it uses `options.output_vars`/`log` or `enable_rails_exceptions`.
- `enable_rails_exceptions: true` (config.yml top-level, default False): flows emit `InputRailException` /
  `OutputRailException` events instead [Verified: config.py:1169; flows.co:5-8]. In message-style results these come
  back as a message with role `exception`, not a Python raise [Unverified exact shape].
- Empty user input in `self_check_input` is blocked (fail-closed) [Verified: self_check/input_check/actions.py:75-77].
- Unhandled engine errors in `generate_async` are logged and re-raised (fail-closed) [Verified: llmrails.py:1134-1141].
- Fail-open traps: `passthrough: true` in config (`RailsConfig.passthrough`, config.py:1174) skips prompt alteration;
  `generate_async(options={"rails": {"input": False}})`; `Guardrails.check` result ignored; a rail flow named in
  `rails.input.flows` that does not exist in the loaded Colang [Unverified whether load-time error].

### 2.4 LangChain integration

- `RunnableRails(config, llm=None, tools=None, passthrough=True, runnable=None, input_key="input",
  output_key="output", verbose=False, input_blocked_message="I cannot process this request.",
  output_blocked_message="I cannot provide this response.")` in `nemoguardrails.integrations.langchain.runnable_rails`
  [Verified: runnable_rails.py:44-87]. Importable as `from nemoguardrails.integrations.langchain.runnable_rails import RunnableRails`.
  Typical use: `guardrails | llm` (input rails then LLM) or `guardrails | (prompt | llm)` or `RunnableRails(config, runnable=chain)`.
  The runnable result carries the blocked message as normal output.
- `GuardrailsMiddleware(config_path=None, config_yaml=None, raise_on_violation=False, blocked_input_message=...,
  blocked_output_message=..., enable_input_rails=True, enable_output_rails=True)` plus `InputRailsMiddleware`,
  `OutputRailsMiddleware` for LangChain `create_agent(middleware=[...])` [Verified:
  integrations/langchain/middleware.py:41-66, 240-266]. With `raise_on_violation=False` a violation is only logged
  and a replacement message used (:87-105); `GuardrailViolation` raised when True.

### 2.5 Statically detectable misconfigurations

1. RailsConfig loaded, LLMRails/Guardrails/RunnableRails built, but the model reached via a separate raw client
   (`ChatNVIDIA(...).invoke`, `openai.OpenAI().chat...`) in the same function/module: guardrails object unused on the path.
2. `rails` variable constructed and never `generate*`/`check*`d (dead guard).
3. `Guardrails.check(...)` / `check_async` result not tested for `.status == RailStatus.BLOCKED`.
4. `generate_async(..., options={"rails": {"input": False}})` / `output: False`.
5. `RunnableRails` wrapped around the LLM but the chain's tool-calling LLM or retriever is invoked outside it.
6. `GuardrailsMiddleware(raise_on_violation=False)` on an agent that executes tools (violation not enforced as error).
7. Directory passed to `from_path` whose config.yml has no `rails:` section: needs YAML read (`.yml` in repo).
8. Rails config references model engine `nim` / `nvidia_ai_endpoints` with no api key env: out of scope.

---

## 3. NIM clients

### 3.1 `langchain-nvidia-ai-endpoints` (1.5.0)

Exports: `ChatNVIDIA`, `NVIDIAEmbeddings`, `NVIDIA` (completions), `NVIDIARerank`, `NVIDIARAGRetriever`,
`ChatNVIDIADynamo`, `register_model` [Verified: `__init__.py:46-57`]. Module `langchain_nvidia_ai_endpoints`
(shim `langchain_nvidia`).

- `ChatNVIDIA(*, model=None, nvidia_api_key=None, api_key=None, base_url=None, temperature=None,
  max_completion_tokens=None, top_p=None, seed=None, stop=None, default_headers=None, **kwargs)` [Verified:
  chat_models.py:504-518]. Extra kwargs include `timeout` (client transport option, popped at :599) and `verify_ssl`.
  Subclass of `BaseChatModel`: `invoke/ainvoke/stream/batch` are model-call sources.
- Default base URL `https://integrate.api.nvidia.com/v1` (env `NVIDIA_BASE_URL`), key env `NVIDIA_API_KEY`
  [Verified: _common.py:52-53,73-76]. `is_hosted` when host is `integrate.api.nvidia.com` (:224).
  Self-hosted NIM: `base_url="http://host:8000/v1"`.
- **Timeout**: `timeout: float = 60` seconds (ge=0) in the shared client, used for HTTP requests and 202-poll window
  [Verified: _common.py:125-129, 490, 507, 748]. `timeout=0` reading unclear [Unverified: whether 0 disables].
- **Retries**: NO `max_retries` parameter in `ChatNVIDIA` or `_common.py` [Verified: grep found none]. No built-in
  retry; LangChain `.with_retry()` is user-side.
- `bind_tools(tools, *, tool_choice=None, **kwargs)` [Verified: chat_models.py:1124]; docstring: `strict` mode always
  on; `tool_choice` in `auto|none|any|required|str|dict`. Tools may be dict, type, callable or BaseTool (standard
  LangChain). Also `bind_functions` :1206, `with_structured_output` :1216 (with fallback runnable). Tool call output:
  `AIMessage.tool_calls` (model-controlled args), as in other LangChain chat models.
- `NVIDIAEmbeddings(*, model, nvidia_api_key, api_key, base_url, trucate (sic, typo in parameter name),
  dimensions)` [Verified: embeddings.py:85-95]: embeddings, not model-output source.

### 3.2 OpenAI-compatible NIM via `openai`

`openai.OpenAI(base_url="https://integrate.api.nvidia.com/v1", api_key=os.environ["NVIDIA_API_KEY"])` then
`client.chat.completions.create(model="meta/llama-...", messages=..., tools=...)`. Surface identical to plain OpenAI
(see research-direct-sdk.md): same timeout (600 s read), `max_retries=2`, same tool schema, same `tool_calls`.
Recognition: `base_url` constant containing `integrate.api.nvidia.com`, `build.nvidia.com`, `api.nvcf.nvidia.com`, or
a self-hosted `.../v1` URL [Verified base host: _common.py:73-76,224; others Unverified]. Differences that matter:
the `api_key` is an `nvapi-...` key (`NVIDIA_API_KEY`); tools support depends on the model (not API surface);
`openai` `tool_choice` with NIM is server-dependent [Unverified]; `max_tokens` is the documented limit param on NIM
chat completions and `max_completion_tokens` is accepted by ChatNVIDIA [Unverified for raw OpenAI endpoint].
Nothing else differs for agentcanary: model the call as an OpenAI source regardless of base_url; the base_url only
adds provenance ("third-party hosted", relevant to data-egress rules).

---

## 4. Proposed recognition

### NAT
- Sources: `runner.result(...)`/`result_stream()` from `session.run`; inside tools, `builder.get_llm(...)` clients
  (framework-native; fall through to the LangChain model adapter) -- model class is YAML-defined, so mark as "unknown
  model, LangChain-wrapped".
- Tool defs: `@register_function(config_type=...)` async generator yielding `FunctionInfo.from_fn(fn)` /
  `FunctionInfo.create(single_fn=..., input_schema=...)`. Model-controlled params: parameters of `fn` (all) or fields of
  `input_schema`. NOT `config.*` (developer-controlled). `register_function_group` yields a `FunctionGroup` with several fns [Unverified shape].
- Approvals: subclass of `HITLMiddleware` with `pre_invoke_prompt` set; `user_interaction_manager.prompt_user_input`
  call before side-effect; both are weak signals (the decision logic is arbitrary).
- Limits: agent `max_iterations` / `max_tool_calls` (default 15 in YAML, or in Python `ToolCallAgentWorkflowConfig(...)`
  constructed directly); `tool_call_max_retries`; `parse_agent_response_max_retries`; LLM `num_retries`;
  `do_auto_retry=False` disables retry; timeouts: `TimeoutMiddlewareConfig.timeout`, MCP `tool_call_timeout`.
  Disabling: very large int (no None). `max_tokens` default 300 on nim config.
- MCP: `MCPServerConfig`/`MCPClientConfig(transport="stdio"|"sse"|"streamable-http", url=, command=, args=)` and
  `MCPFrontEndConfig(tool_names=[], server_auth=None)`.
- YAML: add later a `*.yml` adapter keyed on `_type: react_agent|tool_calling_agent|rewoo_agent|mcp_client|nim|timeout`.

### Guardrails
- Model objects: `RailsConfig` (from_path/from_content), `LLMRails`, `Guardrails`, `RunnableRails`,
  `GuardrailsMiddleware`/`InputRailsMiddleware`/`OutputRailsMiddleware`.
- Guard attach: an input guard = `generate*`/`RunnableRails`-wrapped call with a config whose YAML has `rails.input.flows`;
  output guard = `rails.output.flows`. Without reading YAML mark as "guardrail present, coverage unknown".
- Sources: `rails.generate(...)` / `generate_async` / `RunnableRails.invoke` return model-derived text (post-guard).
- Bypass look: raw `llm.invoke`/`openai...create` in same scope as a constructed rails object that does not go through it;
  `options={"rails": {"input": False|"output": False}}`; unchecked `.check()` result; `raise_on_violation=False`.

### NIM clients
- `ChatNVIDIA` / `NVIDIA` as LangChain chat models (inherit LangChain adapter); extras: `timeout` kwarg default 60,
  no `max_retries`; `bind_tools` tool binding. `openai.OpenAI(base_url=...nvidia...)` = OpenAI adapter + provenance tag.

### Candidate new rules
- NVIDIA-001: agent run (NAT YAML or `ChatNVIDIA` tool loop) with no iteration cap / cap above a threshold.
- NVIDIA-002: `GuardrailsMiddleware(raise_on_violation=False)` or `check()` result unchecked on a tool-executing agent.
- NVIDIA-003: `LLMRails`/`Guardrails`/`RunnableRails` constructed but model called through a raw client in the same module.
- NVIDIA-004: `options={"rails": {"input": False}}` / `"output": False` on a generate call.
- NVIDIA-005: NAT MCP front end with empty `tool_names` and no `server_auth`.
- NVIDIA-006: NAT `mcp_client` over `sse`/`streamable-http` with no `auth_provider`, or `stdio` with command from variable.
- NVIDIA-007: NAT LLM provider with `do_auto_retry: false` or `num_retries` very high [YAML].
- NVIDIA-008: `ChatNVIDIA(..., timeout=0)` or no `timeout` plus no external retry/backoff (60 s default, no retries).
- NVIDIA-009: NAT `HITLMiddleware` subclass whose pre-invoke handler always returns None (approval that never blocks).
- NVIDIA-010: deprecated `LLMRails` import (0.25+) -- informational.

## Unverified

- Official docs pages (docs.nvidia.com NAT and Guardrails): guessed URLs gave 404; no WebSearch performed.
- Runtime behavior of `max_iterations<=0`, `timeout=0`, `InputRailException` result shape, missing-flow error.
- Per-function middleware key in NAT YAML, MCP per-tool filtering, `register_function_group` return shape.
- Whether legacy `aiq` shims still ship; raw NIM OpenAI endpoint parameter nuances.
