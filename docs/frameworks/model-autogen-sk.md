# Security model: Microsoft AutoGen, AG2 and Semantic Kernel Python (versioned)

Scope: static analysis of agent APPLICATIONS built on these frameworks. Method: wheels
read with `pip download --no-deps` (never installed), 2026-12-07. Tags: [V] read in
source, [U] not verified. Evidence (verbatim excerpts): the raw excerpts (not published)
(file names below as `ev:<file>`). Companions: `research-agent-frameworks.md`, `model-openai.md`.
Versions read: pyautogen 0.2.0/0.2.5/0.2.7/0.2.8/0.2.9/0.2.10/0.2.35; autogen-agentchat
0.4.0/0.4.9.3/0.5.7/0.6.4/0.7.0/0.7.2/0.7.5; autogen-core/-ext 0.7.5 (-ext 0.4.0);
ag2 0.3.2/0.8.0/0.9/0.10.0/1.4.1; semantic-kernel 1.0.0/1.10.0/1.14.0/1.20.0/1.25.0/1.30.0/1.37.0/1.47.0.
No changelog was fetched: "since" claims come from diffing wheels, so boundaries are
bracketed (e.g. "0.7.1-0.7.2").

## 0. Identity and import signals (what an adapter must detect)

Three unrelated lines share the name AutoGen. The adapter decides by import root:

| Line | PyPI package | Import root | Notes |
|---|---|---|---|
| AutoGen 0.2 | `pyautogen` <=0.2.35 (also published as `autogen` [U]) | `autogen` | `ConversableAgent` family. [V] |
| AG2 0.x | `ag2` 0.3..0.14 (fork of 0.2) | `autogen` | Same root as 0.2; `autogen.agentchat.group`, `autogen.tools`, `autogen.agents.experimental`. [V] |
| AG2 1.x | `ag2` >=1.0 | `ag2` | New API (`ag2.Agent`, `ag2.tool`, `Toolkit`, `Plugin`); wheel 1.4.1 has no `autogen` package. [V] |
| AutoGen 0.4+ | `autogen-agentchat`, `autogen-core`, `autogen-ext` >=0.4 | `autogen_agentchat`, `autogen_core`, `autogen_ext` | Rewrite; also `autogen_ext` extras. [V] |
| Semantic Kernel | `semantic-kernel` 0.9..1.47 | `semantic_kernel` | [V] |

Traps: (a) `import autogen` is ambiguous between 0.2 and AG2 0.x (same classes); disambiguate
by the installed distribution (`ag2` vs `pyautogen`) or treat as one model "autogen-classic".
(b) `pyautogen` 0.10.0 on PyPI is only a proxy for `autogen-agentchat` (`pyautogen/__init__.py` only)
[V ev:pyautogen-0.2.0-0.2.10-history]; 0.2.x wheels are no longer listed by `pip index`, but were
downloadable by exact pin. (c) range checks must key on the import root, not the distribution name. (d) AutoGen 0.4 is in maintenance in favour of Microsoft
Agent Framework [U, not read here]. Qualified roots to match: `autogen.ConversableAgent`,
`autogen.AssistantAgent`, `autogen.UserProxyAgent`, `autogen.GroupChat`, `autogen.GroupChatManager`,
`autogen_agentchat.agents.AssistantAgent`, `autogen_core.tools.FunctionTool`, `semantic_kernel.Kernel`.

## 1. Tool definitions and model-controlled parameters

All arguments the LLM emits as tool/function-call arguments are model-controlled (prompt-injectable).

### 1.1 AutoGen 0.2 and AG2 0.x (`autogen`)  [V ev:pyautogen-0.2.35-agents]
- `ConversableAgent.register_for_llm(*, name=None, description=None, api_style="function")` decorator
  (caller side, advertises the schema) plus `register_for_execution(name=None)` (executor side).
  A tool works only when both sides are registered. Param types come from annotations; every parameter is model-controlled.
- `autogen.register_function(f, *, caller, executor, name=None, description=None)` registers both in one call
  (0.2.35 `conversable_agent.py:2874`; AG2 0.10 `:4208`).
- `ConversableAgent.register_function(function_map)` (`:2475`): execution-only map name->callable, no schema sent to the LLM.
- AG2 0.x adds `autogen.tools.tool` / `Tool` / `Toolkit` and `functions=[...]` on agent constructors [U: not read in detail].
- Executor agent for tool calls is typically `UserProxyAgent`; with `human_input_mode="NEVER"` and `code_execution_config=False`
  it still executes registered functions (execution of registered tools is independent of `code_execution_config`) [U: inferred from `generate_tool_calls_reply` structure, not traced].

### 1.2 AG2 1.x (`ag2`)  [V ev:ag2-1.4.1]
- `ag2.tool` decorator, `ag2.Toolkit`, `ag2.tools.Tool` subclasses. Model-controlled: all declared parameters except `Context`/`Inject`/`Depends` injected ones.
- Class tools (`ag2.tools`): `SandboxShellTool`, `ShellTool`, `SandboxCodeTool`, `CodeExecutionTool`, `AnthropicBashTool`, `FilesystemToolkit`, `MCPToolkit`, `MCPServerTool`, `SkillsTool`/`SkillsToolkit`, `WebSearch`-family (`TavilySearchTool`, `DuckDuckSearchTool`, `PerplexitySearchToolkit`), `MemoryTool`.

### 1.3 AutoGen 0.4+  [V ev:autogen-core-0.7.5, ev:autogen-agentchat-0.7.5]
- `autogen_core.tools.FunctionTool(func, description, name=None, global_imports=[], strict=False)` (0.4.0-0.7.5). Plain callables passed in
  `AssistantAgent(tools=[fn])` are auto-wrapped (description from docstring). Parameters model-controlled; a `cancellation_token` param is framework-injected.
- `AssistantAgent(tools=..., workbench=...)` (workbench since <=0.5.7; "Tools cannot be used when workbench is set and vice versa").
  `autogen_agentchat.tools.AgentTool` / `TeamTool` wrap agents/teams as tools (present 0.5.7+; absent 0.4.9.3 listing not checked [U]).
- `autogen_ext.tools`: `code_execution.PythonCodeExecutionTool(executor)` (model supplies arbitrary Python `code`), `http.HttpTool`,
  `mcp.McpWorkbench` + `StdioServerParams`/`SseServerParams`/`StreamableHttpServerParams`, `langchain`, `graphrag`, `semantic_kernel` adapters.
- `handoffs=[...]` on `AssistantAgent` gives the model transfer tools.

### 1.4 Semantic Kernel  [V ev:semantic-kernel-1.37.0]
- `@semantic_kernel.functions.kernel_function(func=None, name=None, description=None)` on methods of plugin classes; registered with
  `kernel.add_plugin(obj, plugin_name)` / `kernel.add_function(...)`/`KernelPlugin`. All typed parameters are model-controlled. Same decorator in 1.0.0..1.47.0.
- Prompt functions (`kernel.add_function(prompt=...)`, YAML/Handlebars/Jinja templates) are also exposed to the model when included.
- A plugin class is only exposed to the model when auto/enabled `FunctionChoiceBehavior` (or legacy `ToolCallBehavior`) is set in execution settings.

## 2. Sources (model output or external content)

- AutoGen 0.2 / AG2 0.x: return of `UserProxyAgent.initiate_chat(...)` -> `ChatResult` (`.summary`, `.chat_history`, `.cost`); `ConversableAgent.generate_reply(...)`,
  `a_generate_reply`, `last_message()`, `chat_messages[...]`; `GroupChat.messages`; `GroupChatManager.run_chat`. AG2 0.9+ `agent.run(...)` -> response object [V `conversable_agent.py:1493`].
  Tool return values re-enter the model context (indirect injection): returns of every registered function.
- AutoGen 0.4+: `await agent.run(task=...)` / `team.run(...)` -> `TaskResult.messages`; `run_stream`; `on_messages(...)` -> `Response.chat_message` (`TextMessage`, `ToolCallSummaryMessage`,
  `StructuredMessage` when `output_content_type` set) and `.inner_messages`. Also `model_client.create(...)` -> `CreateResult.content`.
- AG2 1.x: `agent.ask(...)`/run results (`AgentReply`, `AgentRun`) [U: method names inferred from `ag2.__all__`].
- Semantic Kernel: `kernel.invoke(...)` -> `FunctionResult`; `chat_completion.get_chat_message_contents(...)` -> `ChatMessageContent`;
  `ChatCompletionAgent.get_response/invoke` -> `AgentResponseItem`; `kernel.invoke_prompt(...)`.
- External content: SK `HttpPlugin.get/post/put/delete(url: str)` (model-chosen URL; returns body) [V core_plugins/http_plugin.py:27,43];
  `WebSearchEnginePlugin.search`; `SessionsPythonTool` outputs; `autogen_ext.tools.http.HttpTool`, MCP tools; AG2 `autogen.tools.experimental.*` (`browser_use`, `crawl4ai`, `firecrawl`, `tavily`, `duckduckgo`, `wikipedia`, `searxng`).

## 3. Dangerous components, safety knobs, defaults per version

### 3.1 AutoGen 0.2 / AG2 0.x code execution  [V ev:pyautogen-0.2.35-code-exec, ev:pyautogen-0.2.0-0.2.10-history, ev:ag2-0.x]
- `code_execution_config` on `ConversableAgent`/`UserProxyAgent`/`AssistantAgent`: dict or `False`. Keys: `work_dir`, `use_docker`, `timeout`, `last_n_messages`, `executor`.
- DEFAULT differs per class and version (this is the key trap):
  - `ConversableAgent`: 0.2.0 `code_execution_config=None` -> coerced to `{}` (execution ON). By 0.2.10 and 0.2.35 default `False` (ON only if configured) [V: 0.2.0 `conversable_agent.py:117-121`; 0.2.35 `:76`]. AG2 0.3.2 and 0.10.0: `False`.
  - `UserProxyAgent`: 0.2.0 default `None` (-> `{}`, deprecated "None" warning in 0.2.35); 0.2.35 default `{}` (ON, local file execution of any ```python/```sh block from the last message, no confirmation beyond `human_input_mode`).
  - `AssistantAgent`: `code_execution_config=False` effectively (it sets `llm_config`; executes nothing by itself) [U for 0.2.0].
  - `use_docker` default (when execution is enabled and `use_docker` absent): pyautogen 0.2.0-0.2.7 `None` = "docker if the package is available, else run natively with a warning" [V code_utils docstring `:230-232`, `:284`]; pyautogen >=0.2.8: `decide_use_docker(None)` reads env `AUTOGEN_USE_DOCKER`, default `"True"` -> `True` (docker), and `check_can_use_docker_or_throw` raises `RuntimeError` if docker is not running unless `AUTOGEN_USE_DOCKER=0` or `use_docker=False` [V 0.2.8 `code_utils.py:256`, 0.2.35 `:288-324`]. Same in ag2 0.3.2 and 0.10.0 (`code_utils.py:296` / `:221`). Exception: when running inside a docker container (`/.dockerenv`) execution is native regardless.
  - So flag: `use_docker=False` (explicit), env `AUTOGEN_USE_DOCKER=0`/`False`, `executor=LocalCommandLineCodeExecutor(...)`, any `code_execution_config` on 0.2.0-0.2.7 without `use_docker=True`.
- `autogen.coding.LocalCommandLineCodeExecutor(timeout=60, virtual_env_context=None, work_dir=Path("."), functions=[], functions_module="functions", execution_policies=None)`: runs LLM code on the host.
  `DEFAULT_EXECUTION_POLICY`: bash/shell/sh/pwsh/powershell/ps1/python executed (True); javascript/html/css saved only. `sanitize_command` blocks only `rm -rf`, `mv ... /dev/null`, `dd`, writes to `/dev/sdX`, fork bomb: not a security boundary. Docstring: "This will execute or save LLM generated code on the local machine." `work_dir` defaults to the current directory.
- `autogen.coding.DockerCommandLineCodeExecutor(image="python:3-slim", container_name=None, timeout=60, work_dir=..., bind_dir=None, auto_remove=True, stop_container=True, execution_policies=None)`: safe knob set; network is NOT disabled by the signature (no `network` argument in 0.2.35) [V]. Selected via `code_execution_config={"executor": DockerCommandLineCodeExecutor(...)}`.
- `executor` as string: `"commandline-local"` (local, unsafe) or `"ipython-embedded"` (`EmbeddedIPythonCodeExecutor`, in-process) [V factory.py:26-39]. With `executor` set, `use_docker`, `work_dir` and `timeout` keys raise `ValueError`.
- `autogen.coding.jupyter.*` (`JupyterCodeExecutor`, `EmbeddedIPythonCodeExecutor`), AG2 adds `YepCodeCodeExecutor`; `autogen.tools.experimental.code_execution.PythonCodeExecutionTool` [V ls; knobs U].
- AG2 0.x `autogen.tools.experimental`: `browser_use`, `crawl4ai`, `deep_research` (network egress sources); `autogen.agents.experimental` bundles (e.g. `DiscordAgent`) [V ls, U details].

### 3.2 AG2 1.x  [V ev:ag2-1.4.1]
- `ag2.tools.SandboxShellTool(environment=None, *, allowed=None, blocked=None, ignore=None, readonly=False, name="run_shell_command", ...)`: `environment=None` -> `LocalEnvironment()` = local subprocess on the host (UNSANDBOXED by default). Docstring: `blocked` "is not a security boundary on its own"; use `allowed`/`readonly` or `DockerEnvironment`/`DaytonaEnvironment`. Restricted mode (argv without shell) turns on when any of `allowed`, `blocked`, `ignore`, `readonly` is set.
- `ag2.tools.SandboxCodeTool`, `CodeExecutionTool`, `ShellTool`, `AnthropicBashTool`, `FilesystemToolkit`: same flag pattern: dangerous when the environment is `LocalEnvironment` or omitted. `NetworkPolicy` exists for sandbox networking [U details].
- Human-in-the-loop: `ag2.hitl`, `HumanInputRequest`, `ElicitationPolicy = Literal["ask","decline"]`; middleware `ag2.middleware.halt`; `ag2.policies.*` (`TokenBudgetPolicy`, `SlidingWindowPolicy`...) are context policies, not safety limits [U semantics].

### 3.3 AutoGen 0.4+  [V ev:autogen-ext-0.7.5, ev:autogen-agentchat-0.7.5]
- `autogen_ext.code_executors.local.LocalCommandLineCodeExecutor(timeout=60, work_dir=None, functions=[], functions_module="functions", cleanup_temp_files=True, virtual_env_context=None)`:
  0.7.5 emits `UserWarning` "may execute code on the local machine which can be unsafe ... recommended to use DockerCommandLineCodeExecutor" (absent in 0.4.0 [V]; introduction version [U]). `work_dir` default `Path(".")` in 0.4.0, `None` (temp dir) in 0.7.5 [V].
  Same regex sanitisation as 0.2. Supported languages bash/sh/python/pwsh/javascript.. with execution policies.
- `autogen_ext.code_executors.docker.DockerCommandLineCodeExecutor(image="python:3-slim", ..., timeout=60, bind_dir=None, auto_remove=True, stop_container=True)`. Others: `docker_jupyter.DockerJupyterCodeExecutor`, `jupyter.JupyterCodeExecutor` (host kernel), `azure.ACADynamicSessionsCodeExecutor`.
- There is NO `use_docker` and NO default executor in 0.4+: the app must pass an explicit `code_executor` to `CodeExecutorAgent(name, code_executor, *, description=..., sources=None, ...)` or `PythonCodeExecutionTool(executor)`. Danger is determined by which executor class is passed.
- `CodeExecutorAgent` executes every code block found in incoming messages from `sources` (None = any agent) [V `sources` field]. Mitigation `approval_func` (`Callable[[ApprovalRequest], ApprovalResponse]`) exists in 0.7.2 and 0.7.5, absent in 0.7.0 (introduced 0.7.1 or 0.7.2) [V]. `max_retries_on_error: int = 0`.
- `McpWorkbench` with `StdioServerParams(command=...)` spawns a local process (same class of risk as other MCP stdio) [V ls].

### 3.4 Semantic Kernel  [V ev:semantic-kernel-1.37.0, ev:semantic-kernel-1.0.0-1.14.0]
- `semantic_kernel.core_plugins`: `HttpPlugin` (model-chosen URL, SSRF), `SessionsPythonTool` (Azure Container Apps dynamic sessions; `execute_code`, `upload_file`, `list_files`; remote sandbox; `SessionsPythonSettings`: `timeout_in_sec=100`, `sanitize_input=True`), `WebSearchEnginePlugin`, `TimePlugin`, `MathPlugin`, `TextPlugin`, `WaitPlugin`, `ConversationSummaryPlugin`, `TextMemoryPlugin`, `crew_ai` (1.37+). There is no `FileIOPlugin` in any python version read (only the .NET SDK has it) [V listings].
- Everything else is app code under `@kernel_function`: the framework ships no shell/file tool; flag the body (subprocess, open, requests) of functions that are exposed.
- Agents: `semantic_kernel.agents.ChatCompletionAgent` (1.14+), `AgentGroupChat` (`TerminationStrategy.maximum_iterations: int = 99` [V]), `OpenAIAssistantAgent` / `AzureAIAgent` (hosted code interpreter) [U details].

## 4. Approval, human-in-the-loop and limits, defaults per version

AutoGen 0.2 / AG2 0.x  [V ev:pyautogen-0.2.35-agents]:
| Knob | Default | Notes |
|---|---|---|
| `ConversableAgent(human_input_mode=)` | `"TERMINATE"` | 0.2.0-0.2.35, ag2 0.3.2-0.10.0 |
| `UserProxyAgent(human_input_mode=)` | `"ALWAYS"` | 0.2.35; `"NEVER"` removes HITL entirely |
| `GroupChatManager(human_input_mode=)` | `"NEVER"` | |
| `max_consecutive_auto_reply` | None -> class `MAX_CONSECUTIVE_AUTO_REPLY = 100` | ag2 same. `GroupChatManager`: `sys.maxsize` ("unlimited"). Limit only applies when mode is not `"ALWAYS"`. |
| `is_termination_msg` | None -> `lambda x: content == "TERMINATE"` style default | `UserProxyAgent` default described as "when the message is TERMINATE" [U exact lambda] |
| `initiate_chat(max_turns=None)` | unlimited except auto-reply cap | `silent=False`, `clear_history=True` |
| `GroupChat.max_round` | `10` | `speaker_selection_method="auto"` (an LLM picks speakers), `allow_repeat_speaker=None -> True` |
| `register_for_llm` + `human_input_mode="NEVER"` + `code_execution_config` set | autonomous execution | the dangerous combination |
Flag: `human_input_mode="NEVER"` combined with code execution or shell-like registered tools; `max_consecutive_auto_reply` very large or sys.maxsize.

AutoGen 0.4+  [V ev:autogen-agentchat-0.7.5, ev:autogen-agentchat-versions]:
- Termination is a composable object passed as `termination_condition=` to teams (`RoundRobinGroupChat`, `SelectorGroupChat`, `Swarm`, `MagenticOneGroupChat`, `GraphFlow`), default `None`.
  Classes (`autogen_agentchat.conditions`): `MaxMessageTermination(max_messages, include_agent_event=False)`, `TextMentionTermination(text, sources=None)`, `StopMessageTermination`, `TokenUsageTermination`, `HandoffTermination(target)`, `TimeoutTermination(timeout_seconds)`, `ExternalTermination`, `SourceMatchTermination`, `TextMessageTermination`, `FunctionCallTermination`, `FunctionalTermination`; combine with `|` / `&`.
  Team `max_turns: int | None = None` (no cap). A team with no `termination_condition` and no `max_turns` can loop forever (flag).
- `AssistantAgent`: `max_tool_iterations: int = 1` (`Field(default=1, ge=1)`, since 0.6.x; absent 0.5.7), `reflect_on_tool_use` default False (True when `output_content_type` set), `model_client_stream=False`. Multiple tool calls are executed in one step without confirmation: no tool-approval parameter exists on `AssistantAgent` in any 0.4.x-0.7.5 (`approval_func` is only on `CodeExecutorAgent`).
- `UserProxyAgent(name, *, description, input_func=None)` (`autogen_agentchat.agents`) is the HITL gate; in a team it pauses for input. Absence of it in a team with code/tool execution = no HITL. `HandoffTermination` to a user is the other documented HITL pattern.
- Agent behaviour on tool error: `CodeExecutorAgent.max_retries_on_error=0`.

Semantic Kernel  [V ev:semantic-kernel-1.37.0, ev:semantic-kernel-1.0.0-1.14.0]:
- `FunctionChoiceBehavior.Auto(auto_invoke=True, filters=None, **kwargs)` (1.14+): `maximum_auto_invoke_attempts = DEFAULT_MAX_AUTO_INVOKE_ATTEMPTS = 5`; `Auto(auto_invoke=False)` and `NoneInvoke()` set 0 (the model only proposes; the app must call). `Required(...)` also takes `auto_invoke`. `auto_invoke_kernel_functions` is derived (`maximum_auto_invoke_attempts > 0`). `filters={"included_plugins": [...], "excluded_functions": [...], ...}` restrict what the model can see. **`FunctionChoiceBehavior.Auto()` with no filters exposes every function of every plugin on the kernel and auto-invokes up to 5 rounds with no approval.**
- Legacy 1.0.0-1.13: `ToolCallBehavior.AutoInvokeKernelFunctions` / `EnableKernelFunctions` / `EnableFunctions(auto_invoke=...)` / `RequiredFunction` (`function_call_behavior.py`, default `max_auto_invoke_attempts = 5`); deprecated in favour of `FunctionChoiceBehavior` (introduced 1.1x, present in 1.14.0) [V presence; deprecation notice [U]]. `ToolCallBehavior` removal version [U].
- Approval/guard filters: `FilterTypes.FUNCTION_INVOCATION`, `PROMPT_RENDERING`, `AUTO_FUNCTION_INVOCATION`; registered with `kernel.add_filter(filter_type, fn)` or `@kernel.filter(FilterTypes.X)`. Auto-invocation filter context can `terminate`/replace the result and is the only built-in place for per-call approval. A kernel with auto-invoke and no `AUTO_FUNCTION_INVOCATION` filter has no approval gate.
- Agent loops: `ChatCompletionAgent(function_choice_behavior=None -> Auto by default from kernel settings [U exact default])`; `AgentGroupChat` `TerminationStrategy.maximum_iterations = 99`; `KernelFunctionTerminationStrategy`, `RegexTerminationStrategy` etc.
- Stepwise planners (`FunctionCallingStepwisePlanner`, `SequentialPlanner`, `Plan`) default `max_iterations` [U].

## 5. Removed or renamed APIs

| Item | Change | Evidence |
|---|---|---|
| `pyautogen` <=0.2.35 -> `autogen-agentchat` 0.4 | New package, new roots (`autogen_agentchat/core/ext`), async-only actor API, `ConversableAgent`/`register_for_llm`/`code_execution_config`/`use_docker`/`human_input_mode` do NOT exist in 0.4 | [V] |
| AG2 fork | `ag2` 0.3+ keeps `autogen` root and 0.2 API; 1.x replaces it with `ag2` root | [V] |
| `use_docker` default | `None` (docker if available, else native) in 0.2.0-0.2.7; `True`-via-env in >=0.2.8 | [V] |
| `ConversableAgent(code_execution_config=None)` | default `None`->`{}` in 0.2.0; `False` later; `None` deprecated warning | [V] |
| 0.2 `AssistantAgent`/`UserProxyAgent` | exist in `autogen_agentchat.agents` (0.4+) with different signatures; `UserProxyAgent` has no code execution there | [V] |
| `CodeExecutorAgent` | 0.4.0 `(name, code_executor, *, description)`; 0.4.9.3 adds `sources`; 0.7.2 adds `approval_func`; later adds `max_retries_on_error` | [V] |
| `AssistantAgent.max_tool_iterations` | added 0.6.x (absent 0.5.7) | [V] |
| SK `ToolCallBehavior` -> `FunctionChoiceBehavior` | 1.0.0 only legacy; 1.14.0 has `function_choice_behavior.py` | [V] |
| SK `semantic_kernel.planners` | present through 1.30.0; absent from 1.37.0 | [V] |
| SK pre-1.0 (0.x) | `semantic_kernel.skill_definition.sk_function`, `native_function`; removed by 1.0 [U not read beyond name `semantic_kernel-0.9.0b1` unpacked] | [U] |

## 6. Rules worth adding (one line each)

1. AGENT-EXEC-01: `UserProxyAgent`/`ConversableAgent` with truthy `code_execution_config` and `use_docker=False`, `AUTOGEN_USE_DOCKER` off, or `executor=LocalCommandLineCodeExecutor(...)` (autogen<=0.2.35, ag2 0.x): host code execution of LLM output.
2. AGENT-EXEC-02: `code_execution_config` present with no `use_docker` on pyautogen 0.2.0-0.2.7: native fallback when docker is missing; `{}` default on `UserProxyAgent` 0.2.x enables execution.
3. AGENT-HITL-01: `human_input_mode="NEVER"` on an agent that executes code or registered tools (0.2 / AG2 0.x).
4. AGENT-LIMIT-01: `max_consecutive_auto_reply` above 100 or `sys.maxsize`, or `GroupChat(max_round=...)` very high with `speaker_selection_method="auto"` (0.2 / AG2 0.x).
5. AGENT-EXEC-03 (0.4+): `autogen_ext.code_executors.local.LocalCommandLineCodeExecutor` passed to `CodeExecutorAgent` or `PythonCodeExecutionTool`; also `JupyterCodeExecutor`. Docker/ACA executors are safe-by-default.
6. AGENT-HITL-02 (0.4+): `CodeExecutorAgent` without `approval_func` (>=0.7.2), and `sources` unset: executes code from any agent.
7. AGENT-LIMIT-02 (0.4+): team without `termination_condition` and `max_turns`; `MaxMessageTermination` absent in a `SelectorGroupChat`.
8. AGENT-TOOL-01: `FunctionTool` / `@register_for_llm` / `@kernel_function` body that reaches subprocess, `eval`, `open`, `requests` with a model-controlled parameter.
9. AGENT-MCP-01 (0.4+): `McpWorkbench(StdioServerParams(command=<non-literal>))`.
10. AGENT-SK-01: `FunctionChoiceBehavior.Auto()` (or `ToolCallBehavior.AutoInvokeKernelFunctions`) without `filters` and without an `AUTO_FUNCTION_INVOCATION` filter, on a kernel that has plugins with side effects (1.0.0+).
11. AGENT-SK-02: `kernel.add_plugin(HttpPlugin(), ...)` combined with auto-invoke: model-chosen URL (SSRF/exfiltration) (1.0.0+).
12. AGENT-AG2-01: `SandboxShellTool`/`SandboxCodeTool`/`ShellTool` with `environment` omitted or `LocalEnvironment()`; `blocked=` alone is not a boundary (ag2 1.x).
13. AGENT-SRC-01: results of `initiate_chat`, `run`, `TaskResult.messages`, `kernel.invoke`, `get_chat_message_contents` are LLM output (taint source) feeding sinks.

## 7. Spec sketch (YAML)

```yaml
frameworks:
  - id: autogen-classic            # pyautogen <=0.2.x and ag2 0.x, import root autogen
    versions: {pyautogen: ">=0.2,<0.3", ag2: ">=0.3,<1.0"}
    detect: {imports: [autogen]}
    tool_decorators:
      - {id: autogen.register-for-llm, calls: [autogen.ConversableAgent.register_for_llm, autogen.register_function], params: model-controlled}
    capability_tools:
      - {id: autogen.local-exec, class: autogen.coding.LocalCommandLineCodeExecutor, capability: shell}
      - {id: autogen.docker-exec, class: autogen.coding.DockerCommandLineCodeExecutor, capability: sandboxed-exec}
    code_execution:
      kw: code_execution_config
      classes: [autogen.ConversableAgent, autogen.UserProxyAgent, autogen.AssistantAgent]
      default_by_class: {autogen.ConversableAgent: "false (None->{} in 0.2.0)", autogen.UserProxyAgent: "{} (execution on)"}
      use_docker: {kw: use_docker, default: {"pyautogen>=0.2.0,<0.2.8": "none-docker-if-available", "pyautogen>=0.2.8": "true-via-AUTOGEN_USE_DOCKER", "ag2>=0.3": "true-via-AUTOGEN_USE_DOCKER"}}
    limits:
      - {id: ag.human-input, kw: human_input_mode, default: {ConversableAgent: TERMINATE, UserProxyAgent: ALWAYS, GroupChatManager: NEVER}, risky: [NEVER]}
      - {id: ag.max-auto-reply, kw: max_consecutive_auto_reply, default: 100, manager_default: sys.maxsize}
      - {id: ag.max-round, class: autogen.GroupChat, kw: max_round, default: 10}
  - id: autogen-agentchat          # 0.4+
    versions: {autogen-agentchat: ">=0.4"}
    detect: {imports: [autogen_agentchat, autogen_core, autogen_ext]}
    tool_decorators:
      - {id: ag4.function-tool, calls: [autogen_core.tools.FunctionTool], params: model-controlled}
    capability_tools:
      - {id: ag4.local-exec, class: autogen_ext.code_executors.local.LocalCommandLineCodeExecutor, capability: shell}
      - {id: ag4.jupyter, class: autogen_ext.code_executors.jupyter.JupyterCodeExecutor, capability: python-exec}
      - {id: ag4.docker-exec, class: autogen_ext.code_executors.docker.DockerCommandLineCodeExecutor, capability: sandboxed-exec}
      - {id: ag4.code-agent, class: autogen_agentchat.agents.CodeExecutorAgent, approval_kw: approval_func, approval_since: "0.7.2", sink_kw: code_executor}
      - {id: ag4.py-tool, class: autogen_ext.tools.code_execution.PythonCodeExecutionTool, sink_arg: 0}
      - {id: ag4.mcp, class: autogen_ext.tools.mcp.McpWorkbench, capability: mcp}
    limits:
      - {id: ag4.team-limits, classes: [autogen_agentchat.teams.RoundRobinGroupChat, autogen_agentchat.teams.SelectorGroupChat, autogen_agentchat.teams.Swarm], kws: [termination_condition, max_turns], default: null}
      - {id: ag4.tool-iters, class: autogen_agentchat.agents.AssistantAgent, kw: max_tool_iterations, default: 1, versions: {autogen-agentchat: ">=0.6"}}
  - id: ag2-next                   # ag2 >=1.0, import root ag2
    versions: {ag2: ">=1.0"}
    detect: {imports: [ag2]}
    capability_tools:
      - {id: ag2.shell, classes: [ag2.tools.SandboxShellTool, ag2.tools.ShellTool], capability: shell, safe_kw: [allowed, readonly], backend_kw: environment, default_backend: LocalEnvironment}
  - id: semantic-kernel
    versions: {semantic-kernel: ">=1.0"}
    detect: {imports: [semantic_kernel]}
    tool_decorators:
      - {id: sk.kernel-function, calls: [semantic_kernel.functions.kernel_function], params: model-controlled}
    capability_tools:
      - {id: sk.http, class: semantic_kernel.core_plugins.HttpPlugin, capability: http-fetch, taint_in: web}
      - {id: sk.sessions-python, class: semantic_kernel.core_plugins.SessionsPythonTool, capability: sandboxed-exec}
    limits:
      - {id: sk.auto-invoke, calls: [semantic_kernel.connectors.ai.FunctionChoiceBehavior.Auto], versions: {semantic-kernel: ">=1.14"}, kws: {auto_invoke: {default: true}, filters: {default: null}}, max_attempts: 5}
      - {id: sk.legacy-auto-invoke, calls: [semantic_kernel.connectors.ai.ToolCallBehavior.AutoInvokeKernelFunctions], versions: {semantic-kernel: ">=1.0,<1.14"}}
      - {id: sk.approval-filter, filter_type: auto_function_invocation, calls: [semantic_kernel.Kernel.add_filter, semantic_kernel.Kernel.filter]}
    removed:
      - {id: sk.planners, paths: [semantic_kernel.planners], versions: {semantic-kernel: ">=1.37"}, status: removed}
```

## 8. Open items [U]

- No changelog or GitHub release notes fetched: introduction versions for `approval_func` (0.7.1 or 0.7.2), the local-executor `UserWarning` (after 0.4.0), `ConversableAgent` default flipping to `False` (between 0.2.0 and 0.2.10), and SK `FunctionChoiceBehavior` (1.0.0 < v <= 1.14.0) need `git log`/release notes.
- `is_termination_msg` default lambda, `UserProxyAgent` tool execution under `code_execution_config=False`, `AgentGroupChat`/`ChatCompletionAgent` default behaviour, SK planner `max_iterations`, `AzureAIAgent`/`OpenAIAssistantAgent` hosted interpreters, AG2 0.x `tools.experimental.*` knobs, AG2 1.x `hitl` semantics and `Agent` entry points: only listed, not read.
- AG2 versions between 0.10 and 1.4.1 not diffed (the `autogen` -> `ag2` root switch boundary is somewhere in 1.0..1.4); AutoGen 0.2.35 source was read from a wheel whose pin no longer appears in `pip index`.
- Microsoft Agent Framework (successor to both AutoGen and SK) is out of scope.
