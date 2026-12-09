# Security model: LangChain and LangGraph (versioned)

Scope: static analysis of agent APPLICATIONS built on LangChain / LangGraph, not the libraries.
Method: `pip download --no-deps` of the wheels below, reading source only (never imported),
2026-12-07. Evidence excerpts: the raw excerpts (not published) (E: file name).
Tags: [V] read in source, [U] not verified (inferred or from memory). No changelog was fetched:
"first version" claims are only as exact as the wheels sampled.
Companion: `research-agent-frameworks.md` section 3, `model-openai.md` (same format).

Wheels read: langchain 0.0.350, 0.1.20, 0.2.17, 0.3.27, 1.5.2; langchain-classic 1.1.0;
langchain-core 0.1.53, 0.3.76, 1.9.2; langchain-community 0.0.38, 0.3.31, 0.4.2;
langchain-experimental 0.0.50 to 0.0.65, 0.3.4, 0.4.2; langgraph 0.2.76, 1.0.1, 1.2.25;
langgraph-prebuilt 0.6.4, 1.1.3; langgraph-checkpoint 2.0.9, 4.3.2.

## 0. Version map

| Era | Packages | Agent API | Import path of tools |
|---|---|---|---|
| 0.0.x (to Dec 2023) | `langchain` monolith | `initialize_agent`, `AgentExecutor`, chains | `langchain.tools`, `langchain.agents.agent_toolkits`, `langchain.utilities` |
| 0.1 (Jan 2024) | `langchain` + `langchain-core` + `langchain-community` + `langchain-experimental` | same; `initialize_agent` deprecated, removal="0.3.0" [V E:agent-executor-limits] | `langchain_community.*`, `langchain_experimental.*`; `langchain.*` are re-export shims |
| 0.2 | same | same | same |
| 0.3 (Sep 2024) | same, pydantic 2 | `initialize_agent` removal="1.0" [V]; `langgraph.prebuilt.create_react_agent` is the recommended agent | same |
| 1.x (Oct 2025) | `langchain` 1.x is a NEW small package (`create_agent`, middleware); old code moved to `langchain-classic` (`langchain_classic.*`) | `langchain.agents.create_agent` [V LC15 agents/__init__.py] | `langchain_core.tools`, `langchain_community.*` (0.4.x), `langchain_classic.*` |
| LangGraph 0.x/1.x | `langgraph` (+ `langgraph-prebuilt` from ~0.3.x/0.6, `langgraph-checkpoint`) | `StateGraph`, `create_react_agent` (deprecated in prebuilt 1.1.3 for `create_agent`) [V] | `langgraph.graph`, `langgraph.prebuilt`, `langgraph.types` |

Note: in langchain 1.x `langchain.agents` exports ONLY `create_agent` and `AgentState` [V]. Old names
(`AgentExecutor`, `initialize_agent`, `create_react_agent`...) exist only under `langchain_classic.agents`
(and under `langchain.agents` up to 0.3.x).

## 1. Tool definitions and model-controlled parameters

Every argument of a tool is chosen by the model (prompt-injectable). Exceptions: parameters injected
by the framework (below).

| Qualified path | Versions | Notes |
|---|---|---|
| `langchain_core.tools.tool` (decorator), also `langchain.tools.tool` (re-export) | core 0.1+ [V C01 tools.py:857; LC00 tools/base.py:1], 1.x [V convert.py:18] | Signature 1.x: `return_direct=False, args_schema=None, infer_schema=True, response_format="content", parse_docstring=False, error_on_invalid_docstring=True`. All function params are model-controlled schema fields except injected ones |
| `langchain_core.tools.StructuredTool` (`from_function`), `langchain_core.tools.Tool` | core 0.1+ [V C01 tools.py:702] | Same: params from `args_schema` / signature |
| `langchain_core.tools.BaseTool` subclass (`_run`, `args_schema`, `name`, `description`) | core 0.1+ | `_run` params are model-controlled. `return_direct: bool = False` [V base.py:496]: if True the tool output is the final answer (no model review) |
| `BaseTool.handle_tool_error` / `handle_validation_error` | core 0.1+ [V C01 tools.py:213; base.py:528,543] | Default falsy: errors propagate. `ToolNode.handle_tool_errors` default `True` in langgraph 0.2.76 [V], `_default_handle_tool_errors` in prebuilt 1.1.3 [V] (errors become ToolMessage text, model-visible) |
| `langchain_core.tools.InjectedToolArg`, `InjectedToolCallId` | core 0.2.x+ [U exact] | Param annotated `Annotated[T, InjectedToolArg]` is NOT model-controlled (hidden from schema) |
| `langgraph.prebuilt.InjectedState`, `InjectedStore` (`ToolRuntime` in langchain 1.x) | langgraph 0.2.x+ [V LG0 tool_node.py:675; PB06:854] | Injected from graph state; NOT model-controlled. Everything else in the tool signature is |
| `langchain.agents.create_agent(model, tools, *, system_prompt, middleware, ..., interrupt_before, interrupt_after, ...)` | langchain >=1.0 [V factory.py:827] | `tools` list: each item model-callable |
| `langgraph.prebuilt.create_react_agent(model, tools, *, ..., interrupt_before, interrupt_after, version="v2")` | langgraph 0.2.x .. prebuilt 1.1.3 (deprecated) [V PB11 chat_agent_executor.py:274-306] | same |
| `langgraph.prebuilt.ToolNode(tools, handle_tool_errors=...)` | langgraph 0.2+ | executes AIMessage.tool_calls with model-chosen args |
| `langchain.agents.initialize_agent(tools, llm, agent=AgentType...)`, `AgentExecutor(agent=..., tools=...)` | 0.0.x .. 0.3.x; `langchain_classic` 1.x | `initialize_agent` deprecated since 0.1 [V] |
| `create_react_agent`, `create_tool_calling_agent`, `create_openai_functions_agent`, `create_openai_tools_agent`, `create_structured_chat_agent` in `langchain.agents` | 0.1 .. 0.3 (`langchain_classic.agents` in 1.x) | Return a runnable, to be wrapped by `AgentExecutor` [U exact names per version] |
| `llm.bind_tools([...])` on chat models, `llm.with_structured_output(schema)` | core 0.1.x+ | model emits `AIMessage.tool_calls` / structured object (model output) |

## 2. Sources (model output or external content)

| API | Versions | Why a source |
|---|---|---|
| `BaseChatModel.invoke/ainvoke/stream/batch`, `BaseLLM.invoke/predict`, `ChatOpenAI(...)`, `ChatAnthropic(...)` etc. | core 0.1+ | Return `AIMessage` (`.content`, `.tool_calls`, `.additional_kwargs`) = model output |
| `Runnable.invoke` of any chain `prompt \| llm [\| parser]`; `LLMChain.run/invoke/__call__`; `chain.invoke(...)["text"]` | all | Model output (after parser) |
| `StrOutputParser`, `JsonOutputParser`, `PydanticOutputParser`, `PydanticToolsParser`, `JsonOutputToolsParser` | core 0.1+ | Parsed model output; `*ToolsParser` yields model-chosen tool args |
| `AgentExecutor.invoke/run(...)` -> `["output"]`, `["intermediate_steps"]` (needs `return_intermediate_steps=True`) | 0.0..0.3, classic 1.x | Final answer + observations |
| `CompiledStateGraph.invoke/stream/ainvoke` (result `["messages"][-1].content`) from `create_react_agent` / `create_agent` / `StateGraph(...).compile()` | langgraph 0.x/1.x | Output of an LLM loop; node return values that came from an LLM are tainted |
| Graph node input: the `state` argument of a function registered with `add_node` | langgraph | Carries messages including model output and tool results |
| `llm.with_structured_output(S).invoke(...)` | core 0.1+ | Model-controlled object |
| Retrievers: `retriever.invoke(q)`, `get_relevant_documents` (deprecated 0.1.46 [U]), `vectorstore.similarity_search*`, `as_retriever()` | all | External content (RAG documents) = indirect injection |
| Document loaders `.load()/.lazy_load()`: `WebBaseLoader`, `RecursiveUrlLoader`, `PyPDFLoader`, `AsyncHtmlLoader`, `GmailLoader` ... | community | External content |
| Tool results: `RequestsGetTool`, `DuckDuckGoSearchRun`, `TavilySearchResults`, `WikipediaQueryRun`, `SQLDatabase.run`, `tool.invoke` | all | External content returned to the model |
| `interrupt(value)` return and `Command(resume=...)` payload | langgraph >=0.2.57 [U exact] | Human-provided input (trusted if reviewer authenticated; not a model source) |

## 3. Dangerous components and safety knobs (defaults per version)

### 3.1 Code execution

| Component | Where / versions | Knob and default |
|---|---|---|
| `PythonREPLTool`, `PythonAstREPLTool` (tool name "Python_REPL"/"python_repl_ast"): `exec`/`eval` of model code | `langchain_experimental.tools.python.tool` 0.0.x .. 0.4.2 [V]; `langchain.tools.python` shim removed to experimental by 0.0.350 [V no exec in 0.0.350 package] | No gate. `sanitize_input: bool = True` only strips markdown fences. NOT a sandbox |
| `langchain_experimental.utilities.python.PythonREPL` (`.run`) | experimental 0.0.x..0.4.2 [V] | No gate. `langchain_community.utilities.PythonREPL` raises ImportError in 0.3.31 (moved) [V E:community-dangerous-tools] |
| `create_python_agent`, `create_csv_agent` | `langchain_experimental.agents.agent_toolkits.python / csv` | NO `allow_dangerous_code` parameter in any checked version [V 0.0.50..0.4.2]; the Python REPL is there silently |
| `create_pandas_dataframe_agent` | `langchain_experimental.agents.agent_toolkits.pandas.base` | `allow_dangerous_code: bool = False` from experimental 0.0.61 (absent 0.0.60) [V]; raises ValueError if False. In `langchain` 0.0.350/0.1.x the name only raises ImportError ("moved to langchain experiment") [V] |
| `create_spark_dataframe_agent`, `create_xorbits_agent` | same package | `allow_dangerous_code: bool = False` [V 0.0.65, 0.3.4, 0.4.2] |
| `PALChain` (`from_math_prompt`, `from_colored_object_prompt`) | `langchain_experimental.pal_chain` | `allow_dangerous_code: bool = False` from 0.0.61 [V]; plus `PALValidation` AST checks, `timeout=10`. Docstring: "not a replacement for a proper sandbox" |
| `LLMSymbolicMathChain` | `langchain_experimental.llm_symbolic_math` >=0.3.4 | `allow_dangerous_requests` (name is misleading; gates sympy parse) [V message text; default not read] |
| `LLMBashChain`, `BashProcess(...).run` (`subprocess.run(..., shell=True)`) | `langchain_experimental.llm_bash` 0.0.x..0.4.2 [V] | No gate |
| `ShellToolMiddleware(workspace_root, execution_policy=...)` | `langchain.agents.middleware` >=1.0 [V] | Default `HostExecutionPolicy` = full host access; alternatives `DockerExecutionPolicy`, `CodexSandboxExecutionPolicy` |

### 3.2 Shell, HTTP, SQL, loading tools (community)

| Component | Versions | Knob and default |
|---|---|---|
| `langchain_community.tools.ShellTool` (`commands: str \| list[str]` model-controlled; runs via `BashProcess`) | community 0.0.38, 0.3.31, 0.4.2 [V] | `ask_human_input: bool = False` (prompts on stdin before running when True). Emits a warning "shell tool has no safeguards by default". No `allow_dangerous_*` |
| `RequestsGetTool/PostTool/PatchTool/PutTool/DeleteTool` (`BaseRequestsTool`) | community 0.0.38 [V tools/requests/tool.py:31], 0.3.31 [V], 0.4.2 [V] | `allow_dangerous_requests: bool = False`; `__init__` raises ValueError when not passed True. SSRF / exfiltration risk. NOT in 0.0.350 (langchain monolith) [U] |
| `load_tools([...], allow_dangerous_tools=False)` | community 0.0.38+ [V load_tools.py:628] | `DANGEROUS_TOOLS` = requests, requests_get/post/patch/put/delete, terminal [V 0.3.31:165]; raises ValueError unless `allow_dangerous_tools=True`. Tool names `"python_repl"` and `"terminal"` map to experimental REPL / ShellTool |
| `RequestsToolkit(requests_wrapper, allow_dangerous_requests=False)`, `OpenAPIToolkit.from_llm(...)`, `create_openapi_agent(..., allow_dangerous_requests=False)` | community 0.0.38+ [V openapi/toolkit.py:43,85] | same flag, default False |
| `APIChain.from_llm_and_api_docs(..., limit_to_domains=...)` | langchain 0.0.350 [V api/base.py:118]: `ValueError` if `limit_to_domains` missing or empty. 0.2.17/0.3.27: `limit_to_domains` default empty list [V], domain check in `_check_in_allowed_domain` | In 0.3.x an empty list raises (validator, line ~235 [V]) unless `None` is passed. Passing `limit_to_domains=None` disables the check [U verify semantics] |
| `QuerySQLDatabaseTool` (alias `QuerySQLDataBaseTool`), `SQLDatabase.run/run_no_throw`, `SQLDatabaseToolkit`, `create_sql_agent` | community 0.0.38 name `QuerySQLDataBaseTool`; 0.3.31 and 0.4.2 `QuerySQLDatabaseTool` with deprecated alias [V] | Model SQL runs as given; no read-only or flag. Safety = DB role privileges |
| Graph QA chains (`GraphCypherQAChain`, `ArangoGraphQAChain`, `KuzuQAChain`, `FalkorDBQAChain`, `NebulaGraphQAChain`, `NeptuneSparqlQAChain`, `OntotextGraphDBQAChain`), `WebResearchRetriever` | community 0.3.31 [V] | `allow_dangerous_requests: bool = False` (required True) |
| `FAISS.load_local`, `Annoy.load_local`, `ScaNN.load_local`, `TileDB.load_local`, `TFIDFRetriever.load_local`, `Databricks` / `SelfHostedPipeline` LLMs | community 0.0.38+ [V] | `allow_dangerous_deserialization: bool = False`; pickle load of attacker-writable index = RCE when True |
| `QuipLoader(allow_dangerous_xml_parsing=False)` | community 0.3.31 [V] | XML parser knob |

### 3.3 Deserialization / template loading

| API | Versions | Defaults |
|---|---|---|
| `langchain_core.load.load(obj, ...)` / `loads(text, ...)`, `Reviver` | core 0.1.53 [V]: `secrets_from_env: bool = True`, `valid_namespaces=None`; 0.3.76 [V]: `secrets_from_env: bool = True` | any serialized `lc` object from `DEFAULT_NAMESPACES` can be instantiated; secrets read from env by default |
| same | core 1.9.2 [V load.py:293-360] | `allowed_objects: Iterable \| "all"\|"core"\|"messages" \| None = None` (None -> "core" with pending deprecation warning since 1.3.3), `secrets_from_env: bool = False`, `init_validator=default_init_validator` (blocks jinja2 templates), `DISALLOW_LOAD_FROM_PATH = [langchain_community, langchain]`. Docstring: for untrusted input use `allowed_objects="messages"` |
| First core version with `allowed_objects` and `secrets_from_env=False` | between 0.3.76 and 1.9.2 | [U] exact (advisory fixes were backported to 0.3.x and early 1.x per memory) |
| `langchain.chains.loading.load_chain(path)`, `load_chain_from_config`, `langchain.hub.pull(...)` | langchain 0.3.27 [V] (no safety flag); `langchain_classic` 1.1.0 [V] | Loads configs; prompt/file paths follow `load_prompt` |
| `langchain_core.prompts.loading.load_prompt(path)`, `load_prompt_from_config(config, *, allow_dangerous_paths=False)` | core 1.9.2 [V]; absent in 0.1.53 [U] | `allow_dangerous_paths=False` blocks absolute/`..` paths in config |
| `PromptTemplate(..., template_format="jinja2")`, `jinja2_formatter` | core 0.1+; 1.9.2 uses `SandboxedEnvironment` [V string.py:23-46]; docstring: do not accept jinja2 templates from untrusted sources | template injection when the template comes from user/model |
| `JsonPlusSerializer(pickle_fallback=False, allowed_msgpack_modules=<sentinel>)` (langgraph checkpoint) | checkpoint 4.3.2 [V]: permissive msgpack by default, strict with env `LANGGRAPH_STRICT_MSGPACK=true`; `pickle_fallback=True` allows pickle. 2.0.9 [V]: msgpack `ext_hook` without allowlist | Writable checkpoint store = deserialization risk |

## 4. Approval, human-in-the-loop, limits (defaults per version)

| Mechanism | Versions | Default |
|---|---|---|
| `AgentExecutor(max_iterations=15, max_execution_time=None, early_stopping_method="force", return_intermediate_steps=False)` | 0.0.350 [V agent.py:828-840], 0.3.27 [V], `langchain_classic` 1.1.0 [V] | `max_iterations=15`; `max_iterations=None` removes the limit; `max_execution_time=None` (no wall-clock limit) |
| `AgentExecutor(handle_parsing_errors=...)` | 0.1+ [V 0.3.27:1072, classic:1042] | `False` (parse error raises) in classic 1.1.0 [V]; True/str/callable feeds the error back to the model |
| `HumanApprovalCallbackHandler(approve=_default_approve, should_check=...)` | community 0.0.38, 0.3.31, 0.4.2 [V callbacks/human.py:35] | Interactive stdin approval; only active if passed in `callbacks=[...]` of the run/tool; `should_check` default checks all tools [U verify]; raises `HumanRejectedException` |
| `ShellTool(ask_human_input=False)` | community [V] | no prompt |
| `StateGraph.compile(checkpointer=None, interrupt_before=None, interrupt_after=None)` (`All` or list of node names) | langgraph 0.2.76 [V state.py:511], 1.0.1 [V state.py:807] | no interrupts; interrupts need a checkpointer to resume |
| `langgraph.types.interrupt(value)` + `Command(resume=...)` | langgraph 0.2.76 [V types.py:369], 1.0.1 [V] | Needs a checkpointer; node re-executes from its start on resume (side effects before `interrupt()` run twice) |
| `create_react_agent(..., interrupt_before=None, interrupt_after=None)` | langgraph 0.2.76, prebuilt 0.6.4/1.1.3 [V] | none |
| `create_agent(..., interrupt_before=None, interrupt_after=None, middleware=())` | langchain 1.5.2 [V] | none |
| `HumanInTheLoopMiddleware(interrupt_on: dict[str, bool \| InterruptOnConfig], *, description_prefix=..., interrupt_mode="batched")` | langchain >=1.0 [V human_in_the_loop.py:495] | Tools NOT listed in `interrupt_on` are auto-approved ("If a tool doesn't have an entry, it's auto-approved by default") [V :508]; `False` also auto-approves; decisions approve/edit/reject/respond; needs checkpointer |
| `ToolCallLimitMiddleware(tool_name=None, thread_limit=None, run_limit=None, exit_behavior="continue")`, `ModelCallLimitMiddleware(thread_limit=None, run_limit=None, ...)` | langchain >=1.0 [V] | both limits None = unlimited |
| `config={"recursion_limit": N}` on `invoke/stream` | core 0.3.76 `DEFAULT_RECURSION_LIMIT = 25` [V]; langgraph 0.2.76 uses it [V]; langgraph 1.0.1 `int(getenv("LANGGRAPH_DEFAULT_RECURSION_LIMIT","25"))` [V]; **langgraph 1.2.25 default `"10007"`** [V] | Exceeding raises `GraphRecursionError`. A cyclic graph / ReAct agent in 1.2.x effectively has no step limit unless the app sets `recursion_limit` |

## 5. Removed, renamed, moved APIs

| Old | New | Version [V unless noted] |
|---|---|---|
| `langchain.tools.python.*`, `langchain.agents.agent_toolkits.pandas` (`create_pandas_dataframe_agent`), `utilities.PythonREPL`, `BashProcess`, `LLMBashChain`, `PALChain` in `langchain` | `langchain_experimental.*` | moved before 0.0.350 (shim raises ImportError, with "sandbox the python REPL" text) |
| everything non-core in `langchain.*` (tools, utilities, vectorstores, toolkits, graph chains) | `langchain_community.*` | 0.1.0 (re-export shims with deprecation warnings in 0.1..0.3) |
| `langchain.schema.*`, `langchain.tools.BaseTool` | `langchain_core.*` | 0.1.0 |
| `ShellTool.process` default `BashProcess` | `langchain_experimental.llm_bash.bash.BashProcess` | community 0.0.38 warns "BashProcess has been moved" [V] |
| `QuerySQLDataBaseTool` | `QuerySQLDatabaseTool` (alias kept, deprecated) | community 0.3.31 [V] |
| `initialize_agent`, `AgentType` | `langgraph.prebuilt.create_react_agent`, then `langchain.agents.create_agent` | deprecated 0.1 (removal "0.3.0" [V]); removal "1.0" in 0.3.27 [V]; present in `langchain_classic` 1.x [U] |
| `LLMChain`, `ConversationChain`, `SequentialChain`, `RetrievalQA` | LCEL / `langchain_classic.chains` | deprecated 0.1..0.3; classic in 1.x [U] |
| `langgraph.prebuilt.ToolExecutor`, `ToolInvocation` | `ToolNode` | deprecated 0.2.0, removal "0.3.0" [V tool_executor.py:17] |
| `langgraph.prebuilt.create_react_agent` | `langchain.agents.create_agent` | deprecated in langgraph-prebuilt 1.1.3 [V chat_agent_executor.py:274] |
| `langgraph.prebuilt.HumanInterrupt*`, `ValidationNode` | langchain middleware / pydantic validation | deprecated in prebuilt 1.1.3 [V] |
| `PythonREPL` in `langchain_community.utilities` | `langchain_experimental.utilities.python.PythonREPL` | ImportError in community 0.3.31 [V] |
| `langchain.agents` full API (`AgentExecutor`, ...) | `langchain_classic.agents` | langchain 1.0 [V: 1.5.2 exports only `create_agent`, `AgentState`] |
| `load(...)` default `secrets_from_env=True`, no `allowed_objects` | `secrets_from_env=False`, `allowed_objects` | [U] exact core version; both flags confirmed in 1.9.2 |

## 6. Candidate rules (one line each)

1. `create_pandas_dataframe_agent/create_spark_dataframe_agent/create_xorbits_agent/PALChain(... allow_dangerous_code=True)`: flag explicit opt-in to model-driven code execution (experimental >=0.0.61).
2. Any `PythonREPLTool()`, `PythonAstREPLTool()`, `PythonREPL()`, `create_python_agent`, `create_csv_agent` (no flag exists, silent REPL): flag as code-execution sink; `sanitize_input=True` is not a sandbox (experimental all).
3. `ShellTool()`, `BashProcess`, `load_tools(["terminal"|"python_repl"], allow_dangerous_tools=True)` reachable from an agent without `HumanApprovalCallbackHandler`, `ask_human_input=True` or an interrupt: flag (community/experimental all).
4. `allow_dangerous_requests=True` on `RequestsToolkit`, `Requests*Tool`, `create_openapi_agent`, graph QA chains, `WebResearchRetriever`: SSRF/exfil, flag explicit opt-in; same for `load_tools(..., allow_dangerous_tools=True)` (community 0.0.38+).
5. `*.load_local(..., allow_dangerous_deserialization=True)` where the path is not a literal constant: pickle RCE (community 0.0.38+).
6. `APIChain.from_llm_and_api_docs(...)` with `limit_to_domains=None` (or missing in 0.2/0.3 where the validator may differ): unrestricted outbound requests [U verify None semantics].
7. `AgentExecutor(max_iterations=None)` or `max_execution_time` unset together with `max_iterations=None` (0.0..0.3, classic): unbounded loop. Default 15 is safe.
8. LangGraph: `compile()`/`create_react_agent`/`create_agent` with dangerous tools but no `interrupt_before`/`interrupt_after`, no `interrupt()` in tool or node, and no `HumanInTheLoopMiddleware` entry for that tool (langgraph 0.2+, langchain 1.x).
9. `HumanInTheLoopMiddleware(interrupt_on={...})` that omits a dangerous tool, or maps it to `False`: auto-approved (langchain >=1.0).
10. `interrupt()` used without a checkpointer in `compile(checkpointer=...)`/`create_agent(checkpointer=...)`: cannot resume (langgraph 0.2.57+ [U exact]); and side effects before `interrupt()` in the same node re-run on resume.
11. `recursion_limit` unset on langgraph >=1.2 (default 10007 [V 1.2.25]) for agents with side-effect tools; flag also `recursion_limit` set above a large threshold; <1.0.1 default 25 is fine.
12. `@tool(return_direct=True)` (or `BaseTool.return_direct = True`) on a tool whose output is external content: skips model review; output returned verbatim to the user (core 0.1+).
13. `load()/loads()` on non-literal input: with core <1.x `secrets_from_env` True by default (secret exfil via `lc` secret objects); on 1.x require `allowed_objects="messages"` for untrusted input; flag `allowed_objects="all"` or `valid_namespaces=[...]`, `secrets_from_env=True`, `init_validator=None` (core all).
14. `load_prompt(path)`/`load_chain(path)`/`hub.pull` with non-literal path or `allow_dangerous_paths=True` (core 1.x; langchain <=0.3 no flag).
15. `PromptTemplate(template_format="jinja2")` / `jinja2_formatter` with template from user/model input (core all).
16. `QuerySQLDatabaseTool`/`SQLDatabaseToolkit`/`create_sql_agent`/`db.run` fed by model SQL on a connection with write privileges: flag; no framework knob exists.
17. `JsonPlusSerializer(pickle_fallback=True)`, or a checkpointer on a store writable by untrusted parties, without `LANGGRAPH_STRICT_MSGPACK=true` (checkpoint 4.x).
18. `ShellToolMiddleware()` with default or `HostExecutionPolicy` (langchain >=1.0): host shell; recommend `DockerExecutionPolicy`.
19. Tool function params flow to subprocess/open/eval/requests/SQL sinks with no validation: standard taint from every non-injected parameter of `@tool` / `BaseTool._run` / `StructuredTool` functions.

## 7. Spec sketch

```yaml
types:
  - ctor: langchain.agents.AgentExecutor
    versions: "langchain>=0.0,<1.0"
    type: langchain.agents.AgentExecutor
  - ctor: langchain_classic.agents.AgentExecutor
    versions: "langchain-classic>=1.0"
    type: langchain.agents.AgentExecutor
  - ctor: langgraph.graph.StateGraph
    type: langgraph.graph.StateGraph
tool_decorators:            # params are model-controlled; skip InjectedState/InjectedToolArg/InjectedToolCallId
  - path: [langchain_core.tools.tool, langchain.tools.tool, langchain_core.tools.StructuredTool.from_function]
    versions: "core>=0.1"
tool_bases:
  - path: langchain_core.tools.BaseTool        # subclass `_run` params are tainted
    versions: "core>=0.1"
sources:
  - path: [langchain_core.language_models.chat_models.BaseChatModel.invoke, langchain.agents.AgentExecutor.invoke,
           langgraph.graph.state.CompiledStateGraph.invoke, langchain_core.retrievers.BaseRetriever.invoke]
    kind: model_output_or_external
sinks:
  - path: langchain_experimental.tools.python.tool.PythonREPLTool
    versions: "experimental>=0.0"
    kind: code_exec
    gate: none
  - path: langchain_experimental.tools.python.tool.PythonAstREPLTool
    kind: code_exec
  - path: langchain_experimental.agents.agent_toolkits.pandas.base.create_pandas_dataframe_agent
    versions: "experimental>=0.0.61"
    kind: code_exec
    gate_kwarg: allow_dangerous_code      # default False, error when absent
  - path: [langchain_experimental.agents.agent_toolkits.spark.base.create_spark_dataframe_agent,
           langchain_experimental.agents.agent_toolkits.xorbits.base.create_xorbits_agent,
           langchain_experimental.pal_chain.PALChain]
    versions: "experimental>=0.0.61"
    kind: code_exec
    gate_kwarg: allow_dangerous_code
  - path: [langchain_community.tools.ShellTool, langchain_community.tools.shell.tool.ShellTool]
    kind: shell
    safe_kwarg: {ask_human_input: true}   # default False
  - path: [langchain_community.tools.requests.tool.RequestsGetTool, langchain_community.tools.requests.tool.RequestsPostTool,
           langchain_community.agent_toolkits.openapi.toolkit.RequestsToolkit]
    versions: "community>=0.0.38"
    kind: ssrf
    gate_kwarg: allow_dangerous_requests
  - path: langchain_community.agent_toolkits.load_tools.load_tools
    kind: tool_loader
    gate_kwarg: allow_dangerous_tools
  - path: langchain_community.vectorstores.FAISS.load_local
    kind: deserialization
    gate_kwarg: allow_dangerous_deserialization
  - path: langchain_core.load.load.loads
    versions: "core>=1.3.3"
    kind: deserialization
    require_kwarg: {allowed_objects: "messages"}   # for untrusted input
    flag_kwarg: {secrets_from_env: true}
  - path: langchain_core.load.load.loads
    versions: "core<1.0"
    kind: deserialization
    flag_default: {secrets_from_env: true}
approval:
  - path: langgraph.graph.state.StateGraph.compile
    kwargs: [interrupt_before, interrupt_after]
  - path: [langgraph.prebuilt.create_react_agent, langchain.agents.create_agent]
    kwargs: [interrupt_before, interrupt_after]
  - path: langgraph.types.interrupt
  - path: langchain.agents.middleware.HumanInTheLoopMiddleware    # per-tool via interrupt_on; unlisted = auto-approved
  - path: langchain_community.callbacks.human.HumanApprovalCallbackHandler
limits:
  - path: langchain.agents.AgentExecutor
    kwarg: max_iterations
    default: {"langchain>=0.0,<1.0": 15}
  - path: langgraph.config.recursion_limit     # config key
    default: {"langgraph<1.2": 25, "langgraph>=1.2": 10007}
  - path: [langchain.agents.middleware.ToolCallLimitMiddleware, langchain.agents.middleware.ModelCallLimitMiddleware]
    kwarg: [run_limit, thread_limit]
    default: null
```

## 8. Not verified

- Changelog was not read: first-version claims rest on sampled wheels (e.g. `allow_dangerous_code` first at experimental 0.0.61, absent at 0.0.60; `recursion_limit` default 25 at langgraph 1.0.1, 10007 at 1.2.25, switch version unknown; core `load` hardening version unknown).
- Not read: `InjectedToolArg` introduction, `langchain-mcp-adapters`, file-management toolkits, `SQLDatabaseChain`, `LLMMathChain` body, `HumanApprovalCallbackHandler._should_check`, `APIChain` `limit_to_domains=None` semantics, langgraph 0.3/0.4/0.5/0.6 and langchain 0.1/0.2 core differences beyond sampled wheels.
