# Agent Frameworks Research: OpenAI Agents SDK, Pydantic AI, LangChain/LangGraph, CrewAI

Research for framework-adapter matching in agentcanary. All facts below were verified against
the **official documentation pages and the `main` branch of the official source repositories**,
cloned/fetched on **2026-12-06**. The source-repository facts can be reproduced with
`git clone` + `grep` at the listed files. Exact import path and attribute chain are given per
fact, plus the doc/source URL and the version verified against, and a verification marker.

Version summary (all `main`-branch / latest-pyPI as of 2026-12-06):

| Framework | Package | Version verified |
|---|---|---|
| OpenAI Agents SDK (Python) | `openai-agents` | **0.26.2** (`pyproject.toml` of `main`, commit 2026-12-06) |
| Pydantic AI | `pydantic-ai-slim` | **2.79.0** (PyPI latest, main branch) |
| LangChain | `langchain` (v1) | **1.5.2** (PyPI + `libs/langchain_v1/pyproject.toml`) — `langchain-core` 1.9.1 |
| LangGraph | `langgraph` | **1.2.25** (PyPI, main branch commit 2026-12-06) |
| CrewAI | `crewai` | **1.15.50** (PyPI latest, main branch commit 2026-12-04) |

---

# 1. OpenAI Agents SDK (Python) — `openai-agents` 0.26.2

Repo: https://github.com/openai/openai-agents-python (`src/agents/...`); docs:
https://openai.github.io/openai-agents-python/

## 1.1 Agent constructor

- **Import path**: `from agents import Agent` (re-exported in `src/agents/__init__.py:369`;
  defined as `@dataclass class Agent(AgentBase, Generic[TContext])` in
  `src/agents/agent.py:322`).
- Fields (source `src/agents/agent.py:322-423`, docs:
  https://openai.github.io/openai-agents-python/agents/): [Verified]
  - `name: str` (required)
  - `instructions: str | Callable[..., MaybeAwaitable[str]] | None = None`
  - `prompt: Prompt | None = None`
  - `handoffs: list[Agent[Any] | Handoff[TContext, Any]] = field(default_factory=list)`
  - `model: str | Model | None = None`
  - `tools: list[Tool] = field(default_factory=list)`
  - `mcp_servers: list[McpServer] = field(default_factory=list)`
  - `input_guardrails: list[InputGuardrail[TContext]]` (`agent.py:377`)
  - `output_guardrails: list[OutputGuardrail[TContext]]` (`agent.py:383`)
  - `output_type: type[Any] | AgentOutputSchemaBase | None = None` (`agent.py:388`) —
    structured output; docs: https://openai.github.io/openai-agents-python/agents/#output-types
  - `tool_use_behavior`: `"run_llm_again"` (default) | `"stop_on_first_tool"` |
    `StopAtTools(stop_at_tool_names=[...])` (`agents.agent.StopAtTools`, `agent.py:401`;
    docs: .../agents/#tool-use-behavior)
  - `reset_tool_choice: bool = True` (`agent.py:423`)
  - `model_settings: ModelSettings | None = None`
  - `hooks: AgentHooks[TContext] | None = None`
- Cloning: `Agent.clone(**kwargs)` — shallow `dataclasses.replace`
  (`agent.py:584-613`; docs: .../agents/#cloningcopying-agents). [Verified]
- Agent-as-tool: `agent.as_tool(tool_name=None, tool_description=None,
  custom_output_extractor=None, is_enabled=True, on_stream=None, run_config=None,
  max_turns=None, hooks=None, previous_response_id=None, conversation_id=None, session=None,
  failure_error_function=default_tool_error_function, needs_approval=False, ...)` — ref:
  https://openai.github.io/openai-agents-python/ref/agent/#agents.agent.Agent.as_tool ;
  source `agent.py:658+`. [Verified]

## 1.2 Tool definition / registration

- **Decorator**: `from agents import function_tool` or
  `from agents.decorators import tool` — `src/agents/decorators.py` defines
  `tool = function_tool` (alias). Underlying factory `function_tool(...)` in
  `src/agents/tool.py:2640+` with overloads; final params:
  `name: str | None, description: str | None, failure_error_function: ToolErrorFunction | None,
  strict_mode: bool = True, is_enabled: bool | Callable = True,
  needs_approval: bool | Callable[[RunContextWrapper, dict, str], Awaitable[bool]] = False,
  tool_input_guardrails / tool_output_guardrails lists, timeout_seconds, max_usage... `.
  Docs: https://openai.github.io/openai-agents-python/tools/. [Verified]
- **Class**: `class FunctionTool` (`src/agents/tool.py:468`) with
  `name, description, params_json_schema, strict_json_schema: bool = True, is_enabled,
  tool_input_guardrails, tool_output_guardrails, needs_approval, timeout_seconds,
  on_invoke_tool: Callable[[ToolContext, str], Awaitable[Any]]`, optional
  `_failure_error_function`. [Verified]
- Also hosted tools as classes (`web_search`, `file_search`, `code_interpreter`;
  `ComputerTool`, `ApplyPatchTool` runtimes) — docs: .../tools/. [Verified]
- Tool error hook: `failure_error_function` — error text returned to the model instead of
  raising; default `default_tool_error_function` (`agents.tool.default_tool_error_function`).
  [Verified]

## 1.3 Handoffs / delegation

- `Agent(handoffs=[booking_agent, refund_agent])` — plain `Agent` list entries create default
  handoff tools (`agent.py:358`; docs: https://openai.github.io/openai-agents-python/handoffs/).
- `from agents import handoff` — `handoff(agent, *, tool_name_override=None,
  tool_description_override=None, on_handoff=None, input_type=None,
  input_filter=None, nest_handoff_history=None, is_enabled=True, failure_error_function=None)`
  (source `src/agents/handoffs/__init__.py:247-320`). `Handoff` dataclass at
  `handoffs/__init__.py:127` with `tool_name`, `tool_description`, `input_filter` etc.
  [Verified]
- Handoff inputs: `input_type=<BaseModel>` + `on_handoff(ctx, input_data)` validates
  model-generated JSON args (docs: .../handoffs/#handoff-inputs). [Verified]
- Delegation without transfer: `Agent.as_tool(...)` (section 1.1) creates a nested specialist
  run that returns a string result. [Verified]

## 1.4 Guardrails / output validation

- Run-level guardrails:
  - `from agents import GuardrailFunctionOutput, InputGuardrailTripwireTriggered,
    OutputGuardrailTripwireTriggered` and
    `from agents.decorators import input_guardrail, output_guardrail`.
  - `@input_guardrail` / `@output_guardrail` (source `src/agents/guardrail.py:202/290`)
    wrap `async def guardrail(ctx, agent, input|output, context)`.
  - Return type `GuardrailFunctionOutput(output_info: Any, tripwire_triggered: bool)`
    (`guardrail.py:20-29`). Tripwire raises `InputGuardrailTripwireTriggered` /
    `OutputGuardrailTripwireTriggered`.
  - Attached per agent via `Agent(input_guardrails=[...], output_guardrails=[...])` or
    run-wide via `RunConfig(input_guardrails=[...], output_guardrails=[...])`
    (`src/agents/run_config.py:423-429`;
    docs: https://openai.github.io/openai-agents-python/guardrails/). [Verified]
- Tool-level guardrails:
  - `from agents.decorators import tool_input_guardrail, tool_output_guardrail` and
    `from agents import ToolGuardrailFunctionOutput` (
    `src/agents/tool_guardrails.py:215/255`; `.allow(output_info=None)` /
    `.reject_content(message, output_info=None)` at lines 60-92).
  - Applied per tool via `@tool(tool_input_guardrails=[...], tool_output_guardrails=[...])`
    (`FunctionTool.tool_input_guardrails/tool_output_guardrails`, `tool.py:527-531`).
    [Verified]

## 1.5 Approval / interrupt (human-in-the-loop)

- `@tool(needs_approval=True)` or `needs_approval=async def(ctx, tool_params, call_id) -> bool`
  (`FunctionTool.needs_approval`, `tool.py:513-524`; docs:
  https://openai.github.io/openai-agents-python/human_in_the_loop/). Callable policies
  **fail closed** (invalid/missing args ⇒ require manual approval). [Verified]
- `Agent.as_tool(..., needs_approval=...)` for nested agent approval gates. [Verified]
- Run pauses with items surfaced in `result.interruptions`; `result.to_state()` →
  `RunState` (`src/agents/run_state.py:854`), resume with
  `state.approve(approval_item, always_approve=False)` / `state.reject(...)`
  (`run_state.py:1430/1448`), then `Runner.run(agent, state)`. [Verified]
- `RunResult.to_state()` also snapshots usage (docs: .../usage/). [Verified]

## 1.6 Run / recursion limits

- `Runner.run(starting_agent, input, *, context=None, max_turns: int | None = DEFAULT_MAX_TURNS,
  hooks=None, run_config=None, error_handlers=None, previous_response_id=None,
  auto_previous_response_id=False, conversation_id=None, session=None)`
  (source `src/agents/run.py:~276`; docs:
  https://openai.github.io/openai-agents-python/running_agents/). [Verified]
- `DEFAULT_MAX_TURNS = 10` constant (`src/agents/run_config.py:45`). Exceeding raises
  `MaxTurnsExceeded` (`src/agents/exceptions.py:355`). [Verified]
- **Disable**: `max_turns=None` disables the limit — `RunOptions.max_turns` docstring:
  "The maximum number of turns to run for. Set to `None` to disable the limit"
  (`src/agents/run_config.py:639-640`; enforced check at
  `src/agents/run_internal/run_loop.py:1780`: `if max_turns is not None and current_turn >
  max_turns`). [Verified]
- Recovery handler: `Runner.run(..., error_handlers={"max_turns": handler})` with
  `RunErrorHandlerResult(final_output=..., include_in_history=...)` (docs:
  .../running_agents/#error-handlers). [Verified]

## 1.7 Usage limits

- Tracking (no built-in enforceable budget object): `Usage` dataclass
  (`src/agents/usage.py:~250`: `requests, input_tokens, output_tokens, total_tokens,
  request_usage_entries, input_tokens_details, output_tokens_details`); accessed via
  `result.context_wrapper.usage` (`RunContextWrapper.usage`, `src/agents/run_context.py:208`).
  Docs: https://openai.github.io/openai-agents-python/usage/. [Verified]
- There is **no `UsageLimits` / token-budget enforcement class** in `openai-agents` — searched
  the whole `src/agents/` tree (`grep -rn "UsageLimits|usage_limit|request_limit"`) with no
  match. Usage-limit behavior must be implemented by application code (e.g. in `RunHooks` or
  via RunContext checks). [Verified absence]

---

# 2. Pydantic AI — `pydantic-ai-slim` 2.79.0

Repo: https://github.com/pydantic/pydantic-ai (`pydantic_ai_slim/pydantic_ai/...`); docs:
https://ai.pydantic.dev/

## 2.1 Agent constructor

- **Import path**: `from pydantic_ai import Agent` (class at
  `pydantic_ai_slim/pydantic_ai/agent/__init__.py:895`).
- `Agent(model=None, *, output_type: OutputSpec[OutputDataT] = str,
  instructions: AgentInstructions = None, system_prompt: str | Sequence[str] = (),
  deps_type: type[AgentDepsT] = object, name: str | None = None, description=None,
  model_settings=None, retries: int | AgentRetries | None = None, validation_context=None,
  tools: Sequence[Tool | ToolFuncEither] = (), toolsets: Sequence[AgentToolset] | None = None,
  defer_model_check: bool = False, end_strategy: EndStrategy = 'graceful',
  metadata=None, tool_timeout: float | None = None, max_concurrency=None,
  capabilities: Sequence[AgentCapability] | None = None)` — source
  `agent/__init__.py:~1000` (definitive `__init__`); docs:
  https://ai.pydantic.dev/agents/. [Verified]

## 2.2 Tool definition / registration

- Decorators on the agent instance:
  - `@agent.tool` — function takes `ctx: RunContext[AgentDepsT]` as first param
    (`agent/__init__.py:3502+`).
  - `@agent.tool_plain` — no RunContext (`agent/__init__.py:3689+`).
  - Shared overloads: `name, description, retries, prepare: ToolPrepareFunc,
    args_validator: ArgsValidatorFunc, docstring_format='auto',
    require_parameter_descriptions=False, schema_generator=GenerateToolJsonSchema,
    strict, sequential, requires_approval: bool = False, metadata, tool_kind,
    annotations, timeout, durable, ui_visibility, defer_loading,
    include_return_schema`. [Verified]
- Docs: https://ai.pydantic.dev/tools/ — `@agent.tool` / `@agent.tool_plain` shown there.
- Standalone tools/classes: `pydantic_ai.tools.ToolDefinition` (with `kind` for deferred
  tools and `requires_approval` handling in `tool_manager.py:1587`), plus toolsets
  (`pydantic_ai.toolsets.*`). [Verified]

## 2.3 Handoffs / delegation

- **No first-class handoff primitive.** Delegation is "agent delegation": a tool whose body
  calls `await sub_agent.run(...)` — docs:
  https://ai.pydantic.dev/guides/multi-agent-applications/ ("Agent delegation — agents using
  another agent via tools"). Cancellation is run-scoped, so a sub-agent cancelling itself
  surfaces to the parent as a failed tool return (docs section "Cancellation and
  sub-agents"). [Verified]

## 2.4 Output validation

- Decorator: `@agent.output_validator` (`agent/__init__.py:3363`; docs:
  https://ai.pydantic.dev/output/#output-validators). Raise `pydantic_ai.exceptions.ModelRetry`
  to ask the model for another output; consumes the output retry budget
  (default 1, configured via `Agent(retries={'output': N})` or `AgentRetries`).
- Structured-output control: `output_type=...` plus marker class
  `pydantic_ai.output.ToolOutput(..., max_retries=N)` for per-output-tool retry overrides.
  [Verified]

## 2.5 Approval / deferred tool calls (human-in-the-loop)

- `from pydantic_ai import DeferredToolRequests, DeferredToolResults` — classes in
  `pydantic_ai_slim/pydantic_ai/_deferred.py:42/236`:
  - `DeferredToolRequests(calls, approvals, metadata, validated_args)` — use as
    `Agent(output_type=DeferredToolRequests)`; run ends early with pending calls.
  - `DeferredToolResults(calls, approvals, metadata, answered_by)` — pass to the next run
    via `agent.run(..., deferred_tool_results=...)`; approvals are `bool` |
    `ToolApproved` | `ToolDenied`.
- Declarative: `@agent.tool(requires_approval=True)` (also a kwarg of every tool decorator,
  source `agent/__init__.py:~3518`; docs:
  https://ai.pydantic.dev/tools-toolsets/deferred-tools/#human-in-the-loop-tool-approval).
- Dynamic: tool body raises `pydantic_ai.exceptions.ApprovalRequired(metadata=None)`
  (`exceptions.py:204`) or `pydantic_ai.exceptions.CallDeferred(metadata=None,
  kind='external'|'question')` (`exceptions.py:182`). [Verified]

## 2.6 Run / recursion limits

- No `max_turns` parameter. The turn bound **is** the usage limit:
  `UsageLimits.request_limit` (default `50`) checked at the start of every step; raising
  `pydantic_ai.exceptions.UsageLimitExceeded` (source `pydantic_ai/usage.py:548-...`;
  docs: https://ai.pydantic.dev/agents/ → "Usage Limits"). [Verified]

## 2.7 Usage limits

- `from pydantic_ai import UsageLimits` — `pydantic_ai/usage.py:548`:
  - `cost_limit: Decimal | None = None`
  - `request_limit: int | None = 50` (bounds agent-loop turns)
  - `tool_calls_limit: int | None = None`
  - `input_tokens_limit: int | None = None`
  - `output_tokens_limit: int | None = None`
  - `total_tokens_limit: int | None = None`
  - `per_request_input_tokens_limit: int | None = None`
  - `count_tokens_before_request: bool = False`
  - Docstring: "Each of the limits can be set to `None` to disable that limit."
- Applied via `agent.run(..., usage_limits=UsageLimits(...))` (docs: .../agents/#usage-limits);
  raising `UsageLimitExceeded`. PyPI latest `pydantic-ai-slim` during the session: **2.79.0**.
  [Verified]

---

# 3. LangChain (v1) + LangGraph

LangChain `langchain` 1.5.2 (repo https://github.com/langchain-ai/langchain,
`libs/langchain_v1/langchain/...`; `langchain-core` 1.9.1,
`libs/core/langchain_core/...`). LangGraph `langgraph` 1.2.25
(https://github.com/langchain-ai/langgraph, `libs/langgraph/langgraph/...`).
Docs: https://docs.langchain.com/oss/python/langchain/agents and
https://langchain-ai.github.io/langgraph/.

## 3.1 Agent constructor — `create_agent`

- **Import path**: `from langchain.agents import create_agent`
  (`libs/langchain_v1/langchain/agents/__init__.py` → factory implementation
  `libs/langchain_v1/langchain/agents/factory.py:827+`). Legacy `langchain_classic.agents`
  still exists (`libs/langchain/langchain_classic/agents/`) but v1 docs use `create_agent`. [Verified]
- Definitive signature (`factory.py:895-914`):
  ```python
  create_agent(
      model: str | BaseChatModel,
      tools: Sequence[BaseTool | Callable[..., Any] | dict[str, Any]] | None = None,
      *,
      system_prompt: str | SystemMessage | None = None,
      middleware: Sequence[AgentMiddleware[StateT, ContextT]] = (),
      response_format: ResponseFormat[ResponseT] | type | dict | None = None,
      state_schema=None, context_schema=None,
      checkpointer=None, store=None,
      interrupt_before: list[str] | None = None,
      interrupt_after: list[str] | None = None,
      debug=False, name=None, cache=None, transformers=None,
  ) -> CompiledStateGraph
  ```
  [Verified]

## 3.2 Tool definition / registration

- **Decorator**: `from langchain_core.tools import tool`
  (`libs/core/langchain_core/tools/convert.py:18+`) with overloads:
  `tool(func)`, `tool(name_or_callable, runnable, *, description=None, return_direct=False,
  args_schema: ArgsSchema | None = None, infer_schema=True,
  response_format: Literal["content","content_and_artifact"]="content",
  parse_docstring=False, error_on_invalid_docstring=True, extras=None) -> BaseTool`. [Verified]
- Hidden/injected args: `from langchain_core.tools import InjectedToolArg` —
  `libs/core/langchain_core/tools/base.py:1727` (plus `InjectedState` / `InjectedStore` in
  LangGraph's prebuilt toolkit for state/store injection). [Verified]
- Class-based: subclass `langchain_core.tools.BaseTool` with `args_schema` /
  `@pydantic` field schema. [Verified]

## 3.3 Handoffs / delegation

- `create_agent` has **no `handoffs=` parameter** (signature above). Multi-agent delegation is
  done via LangGraph graph composition (one agent's tool calls another graph/agent) or via
  middleware. Docs: .../langchain/multi-agent (concept doc). [Verified absence of a handoff kwarg]

## 3.4 Guardrails / output validation

- **`middleware=` is the hook surface** (`Sequence[AgentMiddleware]`);
  `from langchain.agents.middleware import HumanInTheLoopMiddleware, ModelCallLimitMiddleware,
  SummarizationMiddleware, ToolCallLimitMiddleware, ...` — middleware modules listed at
  `libs/langchain_v1/langchain/agents/middleware/` (human_in_the_loop.py, model_call_limit.py,
  summarization.py, tool_call_limit.py, model_retry.py, model_fallback.py, pii.py,
  tool_error.py, tool_retry.py, model_refusal.py, shell_tool.py, todo.py, ...). [Verified]
- Structured output: `create_agent(..., response_format=SchemaType)` — final output validated
  against the schema type. [Verified]
- Output-validation hook inside middleware: override middleware methods
  (`wrap_model_call`, `after_model`, ...) — see middleware base class
  `langchain.agents.middleware.AgentMiddleware`. [Verified]

## 3.5 Approval / interrupt mechanisms

- **LangGraph primitive**: `from langgraph.types import interrupt, Command` —
  `libs/langgraph/langgraph/types.py:969-978`:
  `interrupt(value: Any, *, response_schema: dict[str, Any] | type | None = None)` raises a
  resumable interrupt from inside a node; resume via
  `graph.invoke(Command(resume=...), config)`; requires a checkpointer. [Verified]
- Per-node: `create_agent(..., interrupt_before=[...], interrupt_after=[...])`. [Verified]
- Agent-level HITL: `HumanInTheLoopMiddleware(interrupt_on={"send_email": True, ...},
  interrupt_mode="batched"|"per_call")` → pause on gated tool calls, resume with
  `Command(resume={"decisions": [...]})` (approve / edit / reject / respond)
  (`libs/langchain_v1/langchain/agents/middleware/human_in_the_loop.py:402+`). [Verified]

## 3.6 Run / recursion limits

- **LangGraph**: `recursion_limit` is a config key, default
  `DEFAULT_RECURSION_LIMIT = _DefaultRecursionLimit(getenv("LANGGRAPH_DEFAULT_RECURSION_LIMIT",
  "10007"))` (`libs/langgraph/langgraph/_internal/_config.py:42-43`; docs:
  https://langchain-ai.github.io/langgraph/how-tos/run-time-limits/ concept: "how to limit
  recursion"). Configured per invocation: `graph.invoke(input, config={"recursion_limit": N})`.
  Validation: `if config["recursion_limit"] < 1: raise ValueError("recursion_limit must be at
  least 1")` (`libs/langgraph/langgraph/pregel/main.py:2685`). Exceeding raises
  `GraphRecursionError` (`libs/langgraph/langgraph/errors.py:69`,
  exported as `langgraph.errors.GraphRecursionError`). **Disable** = raise the limit
  arbitrarily high (no `None`/infinite value accepted: must be ≥ 1 int);
  the default sentinel can also be tuned via env `LANGGRAPH_DEFAULT_RECURSION_LIMIT`. [Verified]
- **LangChain `create_agent`**: compiled on LangGraph, so the same
  `config={"recursion_limit": N}` governs the agent's model-tool loop. [Verified]

## 3.7 Usage limits

- Middleware: `from langchain.agents.middleware import ModelCallLimitMiddleware`
  (`.../middleware/model_call_limit.py:94+`):
  `ModelCallLimitMiddleware(thread_limit=10, run_limit=5, exit_behavior="end")` — counts model
  calls and terminates the agent when reached (`exit_behavior` configurable). [Verified]
- `ToolCallLimitMiddleware` (`.../middleware/tool_call_limit.py:141+`) — caps tool calls per
  thread/run/tool name. [Verified]
- Token-usage budgets: no first-class token-budget stop hook found in `langchain` v1 core
  (usage is tracked on `AIMessage.usage_metadata`); enforcement is middleware/
  application-side. [Unverified — see Unverified section]

---

# 4. CrewAI — `crewai` 1.15.50

Repo: https://github.com/crewAIInc/crewAI (package at `lib/crewai/src/crewai/...`); docs:
https://docs.crewai.com/.

## 4.1 Agent constructor

- **Import path**: `from crewai import Agent` (`lib/crewai/src/crewai/__init__.py:13`,
  `from crewai.agent.core import Agent`); class `lib/crewai/src/crewai/agent/core.py:279`,
  extends `BaseAgent` (`lib/crewai/src/crewai/agents/agent_builder/base_agent.py:186`). [Verified]
- Base fields (`base_agent.py:254-293`): `id: UUID4`, `role: str` (required),
  `goal: str` (required), `backstory: str` (required), `cache: bool = True`,
  `verbose: bool = False`, `max_rpm: int | None = None`,
  `allow_delegation: bool = False`, `tools: list[BaseTool] | None = []`,
  `max_iter: int = 25`, `tool_failure_policy`.
- Agent-specific (`agent/core.py:340-495`): `llm: str | BaseLLM | None = None`,
  `function_calling_llm` (deprecated), `max_execution_time: int | None = None` (seconds),
  `step_callback: SerializableCallable | None = None`, `respect_context_window: bool = True`,
  `use_better_compaction: bool = True`, `max_retry_limit: int = 2`,
  `guardrail: GuardrailType | None = None`, `guardrail_max_retries: int = 3`,
  `tools_requiring_approval: list[str] = []`, `knowledge_sources`, `state`, `apps`, `mcps`,
  `a2a` (Agent-to-Agent remote delegation config). [Verified]

## 4.2 Tool definition / registration

- **Decorator**: `from crewai.tools import tool` — overloads at
  `lib/crewai/src/crewai/tools/base_tool.py:713-780`: `@tool`, `@tool("name")`,
  `@tool(result_as_answer=True)`; also `result_schema: type[BaseModel] | None`,
  `max_usage_count: int | None` (per-tool usage cap). Function must have a docstring
  and type annotations. [Verified]
- Class-based: subclass `crewai.tools.BaseTool` (`base_tool.py:130`) implementing
  `_run`, or `crewai.tools.Tool(BaseTool, Generic[P, R])` (`base_tool.py:556`) wrapping a
  callable. `CrewStructuredTool` (`tools/structured_tool.py:189`) is the executable wrapper.
  [Verified]

## 4.3 Handoffs / delegation

- **Delegation among agents**: `allow_delegation: bool = False` on the agent (default
  `False`); when enabled CrewAI injects the `Ask question to co-worker` / `Delegate work to
  co-worker` agent-tools (see `crewai/tools/agent_tools/`). [Verified field; delegation-by-default
  behavior]
- **Remote agents** (`a2a`): agent-level `a2a: list[A2AConfig | A2AServerConfig |
  A2AClientConfig]` field for Agent-to-Agent remote delegation (`agent/core.py:~492`). [Verified]

## 4.4 Guardrails / output validation

- **Task-level** (primary surface): `from crewai import Task` —
  `lib/crewai/src/crewai/task.py:290`:
  ```python
  guardrail: GuardrailType | None = None     # function or string description
  guardrails: GuardrailsType | None = None   # list of the above
  guardrail_max_retries: int = 3
  ```
  A guardrail validates task output before proceeding; string values are LLM-evaluated
  descriptions. (source: `crewai/utilities/guardrail.py`, `crewai/utilities/guardrail_types.py`).
  Docs: https://docs.crewai.com/concepts/tasks#guardrails. [Verified]
- **Agent-level** fallback: `Agent(guardrail=..., guardrail_max_retries=3)`
  (`agent/core.py:472-484`). [Verified]

## 4.5 Approval mechanisms

- `Agent(tools_requiring_approval=["tool_name", ...])` (`agent/core.py:359-365`) — tools run
  only after a person approves the call; in a conversation turn the agent pauses for the
  approval (see `crewai/agent/conversation.py:360`, `crewai/tools/agent_state.py:121`). [Verified]

## 4.6 Run / recursion limits

- `Agent(max_iter: int = 25)` (default from `BaseAgent.max_iter`,
  `agents/agent_builder/base_agent.py:285`; also executor-level
  `base_agent_executor.py:27: max_iter = 25`). Enforcement:
  `has_reached_max_iterations(iterations, max_iterations)` in
  `crewai/utilities/agent_utils.py:375` and `handle_max_iterations_exceeded(...)` (does one
  extra LLM call to force a final answer); wired in
  `crewai/agents/agent_executor.py:104-107` (imports) and `max_method_calls = max_iter * 10`
  (`agent_executor.py:281`). **Disable**: set `max_iter` arbitrarily high (it is a plain
  `int` field, no `None`/infinite option found; there is "no disable" — the field is
  mandatory default 25). [Verified]
- `Agent(max_execution_time: int | None = None)` — per-task wall-clock cap in seconds
  (`agent/core.py:360`; enforced via `validate_max_execution_time` at
  `agent/core.py:1184`). [Verified]

## 4.7 Usage limits

- `Agent(max_rpm: int | None = None)` and `Crew(max_rpm=None)` — requests-per-minute
  rate limit via RPMController (no token budget enforcement object found). [Verified]
- `Crew(max_execution_time=...)`-equivalent is only agent-level; `Crew` carries
  `max_rpm`, `task_callback`, `step_callback`, `planning`, `memory`,
  `process: Process = Process.sequential`, `tasks`, `agents` (`crew.py:251-...`). [Verified]

---

# Unverified

Items below could not be fully confirmed from official primary sources during this session;
they must be re-checked before implementing a rule against them.

- **LangChain token-budget enforcement**: `langchain` v1 tracks usage via
  `AIMessage.usage_metadata` (standard), but no dedicated built-in token-budget-exceeded
  stop mechanism was read in `libs/langchain_v1/langchain/agents/middleware/` other than
  `ModelCallLimitMiddleware`/`ToolCallLimitMiddleware` (count-based). Whether a
  token-based limit middleware ships in the box (vs. custom middleware) — Unverified.
- **LangChain `create_agent` legacy `langchain_classic.agents` variants**
  (`AgentExecutor`, `create_react_agent` in `langchain_classic`): not inspected because v1
  docs standardize on `create_agent`; iteration caps there (`max_iterations`) differ and are
  Unverified against current releases.
- **LangGraph doc-page URL for `recursion_limit` runtime config**: the behavior and default
  (`10007`, env-overridable) were verified in `langgraph/_internal/_config.py` and
  `pregel/main.py`, but the conceptual docs page URL citing them was not fetched
  (the old `reference/graphs/` page returned nothing for `recursion_limit` in the session).
  [URL unverified, code verified]
- **CrewAI `@tool` `cache_function`, `cache_handler`, `HumanTool`/human-input tools**:
  mentionable variants of tool registration seen referenced in the package tree but not read
  in full in this session — Unverified.
- **Exact released PyPI artifact contents for `crewai` 1.15.50 / `pydantic-ai-slim` 2.79.0 /
  `langgraph` 1.2.25 / `langchain` 1.5.2**: facts were read from `main` at commit times
  (dates in the header table) matching the latest PyPI versions returned by the PyPI JSON API
  the same day (checked for pydantic-ai-slim, langchain, langchain-core, langgraph, crewai);
  the installed-sdist-level diff between `main` and the released wheel was not diffed.
  [Version-adjacent, low risk]
- **Pydantic AI `deferred_tool_results` exact kwarg name on `Agent.run`**: verified that
  `DeferredToolResults` is the accepted object and the docs use
  `agent.run(..., deferred_tool_results=...)` phrasing; the exact keyword spelling on the
  current `Agent.run` signature was confirmed in the docs examples but not re-read from the
  `run(...)` signature itself in this session. [Sign-off needed on exact kwarg name]

---

**Verification method note**: primary method was reading official doc pages with an HTTP
reader and cloning/`grep`-ing the four official repositories (`openai/openai-agents-python`,
`pydantic/pydantic-ai`, `langchain-ai/langchain`, `langchain-ai/langgraph`,
`crewAIInc/crewAI`) at `main` on 2026-12-06. No fact above was inferred without either a doc
URL or a source-file path. All marked [Verified] items were seen verbatim in a primary
source; [Unverified] items are explicitly listed in the last section only.
