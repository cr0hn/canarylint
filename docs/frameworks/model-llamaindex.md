# LlamaIndex: versioned security model

Source: wheels read without installing (`pip download --no-deps`) and the upstream `CHANGELOG.md`, 2026-12-07.
Evidence (verbatim excerpts) per source: the raw excerpts (not published); file names in brackets below.

Versions read: `llama-index==0.9.48` (legacy, single `llama_index` namespace); `llama-index-core` 0.10.0, 0.10.18,
0.10.25, 0.10.30, 0.10.38, 0.10.67, 0.12.0, 0.14.26; `llama-index-experimental` 0.1.3, 0.5.4, 0.6.6;
`llama-index-tools-{code-interpreter,database,requests,python-file}` 0.7.0/0.7.0/0.8.0/0.7.0;
`llama-index-readers-web==0.8.0`; `llama-index-workflows` 2.26.1; `llama-index-agent-openai==0.4.12`.
Note: PyPI `llama-index-core==0.9.48` is a shim; the legacy code is `llama-index==0.9.48`.

Namespaces. Legacy (<0.10): `llama_index.<x>`. Core (>=0.10): `llama_index.core.<x>`, integrations as separate
packages under `llama_index.<kind>.<name>` (`llama_index.llms.openai`, `llama_index.tools.database`, `llama_index.readers.web`).
A legacy import path such as `llama_index.query_engine` has NO `core`; both forms must be matched.
Version of `llama_index.core.workflow`: 0.10.6x-0.12 in core itself, >=0.14 re-exported from `llama-index-workflows` [workflow.md].

## 1. Tool definitions and model-controlled parameters

| Path | Versions | Model-controlled |
|---|---|---|
| `llama_index.tools.FunctionTool.from_defaults(fn, name, description, fn_schema, async_fn, tool_metadata)` | legacy 0.9.x | all parameters of `fn`; schema built by `create_schema_from_function`; description = `name+signature+docstring` |
| `llama_index.core.tools.FunctionTool.from_defaults(fn, ..., return_direct=False, callback, partial_params)` | core >=0.10 (`return_direct`, `partial_params` later than 0.10.0; present in 0.14.26) | all `fn` parameters except those bound by `partial_params`; `fn_schema` limits which are visible |
| `FunctionTool(fn)` / `tools=[fn]` passed to agents (plain callables auto-wrapped) | core >=0.12.x workflow agents | same |
| `llama_index.core.tools.QueryEngineTool.from_defaults(query_engine, name, description, return_direct=False, resolve_input_errors=True)` | core >=0.10 (legacy: `llama_index.tools.QueryEngineTool`) | the `input` string, forwarded to `query_engine.query` (so it is the model-controlled question to the engine) |
| `llama_index.core.tools.tool_spec.base.BaseToolSpec` subclass, `spec_functions = [...]`, `.to_tool_list()` | all | every parameter of every method listed in `spec_functions`; unlisted methods are not tools |
| `llama_index.core.tools.RetrieverTool`, `ToolMetadata(fn_schema=...)`, `OnDemandLoaderTool`, `LoadAndSearchToolSpec` | core | query string / loader args |
| `CodeActAgent(code_execute_fn=...)` | core >=0.12.2x (workflow agents) | the generated `code: str` handed to the user callback [agents.md] |

`ToolSpec.to_tool_list()` returns FunctionTools, so a tool spec passed to an agent exposes ALL its `spec_functions` unless
`spec_functions=[...]` is given to `to_tool_list` [tools.md].

## 2. Sources

Model output (untrusted for downstream sinks):
- `llm.complete(...)` -> `CompletionResponse.text`; `llm.chat(...)` -> `ChatResponse.message.content`; `llm.predict(prompt, **kw)` -> str;
  `llm.structured_predict(cls, prompt)` -> pydantic object (still model-chosen field values); `astream_*`, `acomplete`, `achat`; all versions.
- `query_engine.query(q).response` (`Response.response`, `llama_index.core.base.response.schema.Response`; legacy `llama_index.response.schema`);
  `aquery`; `chat_engine.chat(msg).response`, `.achat`, `.stream_chat` (`StreamingAgentChatResponse`).
- Legacy agents (<0.13): `agent.chat(...)` / `agent.query(...)` -> `AgentChatResponse.response`, `.sources`; `ReActAgent`, `OpenAIAgent`, `FunctionCallingAgent`.
- Workflow agents (core >=0.12.x): `await agent.run(user_msg)` -> `AgentOutput.response` (ChatMessage) / `.structured_response`;
  stream events `AgentOutput`, `ToolCall(tool_kwargs)`, `ToolCallResult.tool_output` [agents.md]. `ToolCall.tool_kwargs` are model-chosen.
- Program/extractors: `LLMTextCompletionProgram`, `OpenAIPydanticProgram`, `PydanticProgramMode`, output parsers (`PydanticOutputParser.parse`).

External content (indirect prompt injection):
- Retrieved nodes: `retriever.retrieve(q)` -> `NodeWithScore.node.text`/`.get_content()`; `Response.source_nodes`; `index.as_query_engine()` context is
  inserted into the prompt of the answering LLM.
- Loaders: `SimpleDirectoryReader(...).load_data()`, `llama_index.readers.web.{SimpleWebPageReader,BeautifulSoupWebReader,TrafilaturaWebReader,
  AsyncWebPageReader,WholeSiteReader,RssReader,SitemapReader,FireCrawlWebReader,...}.load_data(urls)`, `llama_index.readers.*` (hub), legacy
  `download_loader(...)` (<0.10, downloads and runs code from the hub), `DatabaseReader.load_data`, `DatabaseToolSpec.load_data` [readers.md, sql-and-toolspecs.md].
- Tool return values: `RequestsToolSpec.get_request/post_request/...` (page/API body), web search ToolSpecs, `MCP` tools (`llama_index.tools.mcp`), DB tools.
  Tool outputs are fed back to the model: treat as external content.
- `Document.text` from any reader and the `.metadata` fields (file names, URLs) reach prompts through `MetadataMode.LLM`.

## 3. Dangerous components and safety knobs

### 3.1 PandasQueryEngine / PandasInstructionParser (LLM output executed by `eval`/`exec`)
Paths and ranges [pandas-engine.md]:
- `llama_index.query_engine.PandasQueryEngine`, `llama_index.query_engine.pandas.output_parser.PandasInstructionParser`: legacy 0.9.x. Full engine.
- `llama_index.core.query_engine.PandasQueryEngine` / `llama_index.core.query_engine.pandas.PandasInstructionParser`: full engine in core 0.10.0-0.10.25;
  since 0.10.30 (changelog: "**BREAKING** Moved `PandasQueryEngine` and `PandasInstruction` parser to `llama-index-experimental` (#12419)") the core class is a
  stub whose `__init__` raises `DeprecationWarning` (still true in 0.14.26). Code that imports it from core and constructs it only works on <=0.10.25 (0.10.26-0.10.29 not read).
- `llama_index.experimental.query_engine.PandasQueryEngine`, `llama_index.experimental.query_engine.pandas.PandasInstructionParser`: `llama-index-experimental` >=0.1.3.
  `llama_index.experimental.query_engine.PolarsQueryEngine`: >=0.6.x (read 0.6.6).
- Module docstring in all versions: "provides the LLM access to the `eval` function. Arbitrary code execution is possible ... not recommended ... in a production setting".
- Constructor has no sandbox/approval parameter: `PandasQueryEngine(df, instruction_str=None, instruction_parser=None, pandas_prompt=None, output_kwargs=None,
  head=5, verbose=False, llm=None, synthesize_response=False, response_synthesis_prompt=None)`. `instruction_parser=` can replace the parser (user code could bypass `safe_exec`).
- Execution goes through `exec_utils.safe_exec` / `safe_eval` (a denylist, not a sandbox; it executes with real `eval`/`exec` on restricted builtins):
  | Version | Checks |
  |---|---|
  | legacy 0.9.48 | AST rejects names/attrs starting with `_`; builtins allowlist includes `getattr`, `hasattr`, `setattr`, `type`, `iter`, `next` (known escape primitives); imports allowlist `math,time,datetime,pandas,scipy,numpy,matplotlib,plotly,seaborn` |
  | core 0.10.0-0.10.25 | adds `has_access_to_disallowed_builtin` (names in real builtins not in allowlist) and substring check `"os."`; `getattr/hasattr/setattr/iter/next` removed from allowlist |
  | experimental 0.1.3-0.5.4 | same AST checks, `"os."` substring check dropped; no timeout |
  | experimental 0.6.6 | adds `_DANGEROUS_ATTR_CALLS` (`read_csv`, `to_pickle`, `read_sql`, ... blocked), rejects any `import` statement, adds `polars` to allowed imports, `timeout_seconds=30` via SIGALRM (no-op on Windows) |
  Changelog: "Improved Annotations and Error Handling in utils.py and exec_utils.py (#18153)" (core 0.12.25-ish), "Enhance Pandas Query Engine Output Processor (#16052)" (core 0.11.11 / experimental 0.3.3).
  Exact CVE ids and fixed versions for sandbox escapes are NOT in the changelog; unverified (see end).
- Rule value: any version is dangerous when the question text is attacker-influenced; the 0.6.6 hardening still cannot be called a sandbox.

### 3.2 Text-to-SQL
- `llama_index.core.indices.struct_store.NLSQLTableQueryEngine(sql_database, llm=None, text_to_sql_prompt=None, synthesize_response=True, tables=...)`,
  `SQLTableRetrieverQueryEngine`, `NLSQLRetriever(sql_only=False)`, `SQLDatabase.run_sql(command)`; legacy `llama_index.indices.struct_store.NLSQLTableQueryEngine`,
  `llama_index.query_engine.SQLAutoVectorQueryEngine`. Docstring (0.14.26): "executing arbitrary SQL queries can be a security risk ... use restricted roles, read-only databases, sandboxing"
  [sql-and-toolspecs.md]; the 0.9.48 file has no such note.
- The engine executes the LLM-written SQL verbatim; there is no read-only flag in `SQLDatabase` (`SQLDatabase(engine, include_tables=...)` only scopes the schema shown). `sql_only=True` returns SQL without executing (safe mode).
- `llama_index.tools.database.DatabaseToolSpec` (`llama-index-tools-database`, 0.7.0): `spec_functions = ["load_data", "describe_tables", "list_tables"]`;
  `load_data(query: str)` runs `connection.execute(text(query))`: model-controlled raw SQL, no restriction.

### 3.3 Code execution / network / file tool specs
- `llama_index.tools.code_interpreter.CodeInterpreterToolSpec` (`llama-index-tools-code-interpreter`): `code_interpreter(code: str)` runs
  `subprocess.run([sys.executable, "-c", code])`; docstring: "Arbitrary code execution is possible ... heavy sandboxing". No knobs. 
- `llama_index.tools.python_file.PythonFileToolSpec` (read 0.7.0): reads and parses a given local Python file (check args at the call site).
- `llama_index.tools.requests.RequestsToolSpec(domain_headers=None, timeout_seconds=None)` (0.8.0): `get/post/patch/put/delete_request(url, ...)` model-chosen URL,
  `_valid_url` only checks the URL shape. SSRF surface; `domain_headers` leak credentials to listed domains.
- `CodeActAgent(code_execute_fn=...)` (core >=0.12.2x): executes model code through the user callback; the safety is entirely the callback.
- `llama_index.experimental.param_tuner`, `llama_index.core.query_pipeline` (removed 0.13), `EvaporateExtractor` (`llama-index-program-evaporate` <0.5.2: LLM-generated code
  executed; changelog "Sandbox LLM-generated code execution in EvaporateExtractor (#20676)", core 0.14.15 era) are further exec sinks.
- Other third-party code runners with the same shape: `llama-index-tools-aws-bedrock-agentcore` (code interpreter), `llama-index-tools-azure-code-interpreter`, `llama-index-tools-openai` (hosted tools).
  Not read.

### 3.4 Deserialization
- `llama_index.core.workflow.JsonPickleSerializer` (later renamed `PickleSerializer` upstream, changelog #18943): `Context.from_dict(..., serializer=...)` unpickles; use only on trusted data.
- `SimpleObjectNodeMapping`/`ObjectIndex.from_persist_dir`: pickle; core 0.14.16 changelog "security: add RestrictedUnpickler to SimpleObjectNodeMapping (CWE-502) (#20857)".
- Loading persisted indexes from an untrusted directory (`StorageContext.from_defaults(persist_dir=...)`) reads JSON/pickle store files.

### 3.5 Loaders
- `SimpleDirectoryReader(input_dir, recursive, ...)`: reads any file under the path; changelog "fix: prevent path traversal from symlinks (#18320)" (core 0.12.2x).
  Flag a model/user-controlled `input_dir` / `input_files`.
- `SimpleWebPageReader(html_to_text, metadata_fn, timeout=60)` (readers-web 0.8.0): fetches any URL with `requests.get(url, timeout=...)`; changelog "Add timeout to webpage readers, defaults to 60 seconds (#19503)" (core 0.12.52 era). Earlier versions: no timeout.
  No SSRF protection (no host allowlist, follows redirects) in any reader read.
- Legacy `download_loader(name)` / `download_tool(name)` (0.9.x; `llama_index.readers.download`/`llama_index.download`): fetch and import code from the hub at runtime.

## 4. Approval, human-in-the-loop, limits

| Mechanism | Versions | Default |
|---|---|---|
| `ReActAgent.from_tools(tools, max_iterations=10)` (legacy `llama_index.agent.ReActAgent`) | 0.9.x, core 0.10.0-0.12.x (`llama_index.core.agent.ReActAgent`, `AgentRunner`-based); removed in 0.13.0 | 10; exceeding raises `ValueError("Reached max iterations.")` |
| `OpenAIAgent.from_tools(max_function_calls=5)`, `FunctionCallingAgent(max_function_calls=5)` | 0.9.x-0.12.x (`llama_index.agent.openai`, package `llama-index-agent-openai` from 0.10); removed in 0.13.0 | 5 |
| `FunctionAgent / ReActAgent / CodeActAgent / AgentWorkflow.run(user_msg, max_iterations=None)` | core >=0.12.9x (changelog "add default `max_iterations` arg to `.run()` of 20 for agents (#19035)", core 0.12.47) | `DEFAULT_MAX_ITERATIONS = 20`; `early_stopping_method="force"` raises `WorkflowRuntimeError("Max iterations of N reached! ...")`, `"generate"` asks the LLM for a final answer. Before 0.12.47 workflow agents had no iteration cap |
| `Workflow(timeout=...)` | core 0.10.6x-0.12.x: `timeout: Optional[float] = 10.0`; workflows>=2: `45.0` | `None` disables it |
| `FunctionAgent(..., timeout=None)`, `AgentWorkflow(timeout=None)` (core >=0.12.x) | | no timeout unless set |
| `Workflow(num_concurrent_runs=None)` | workflows 2.x | unlimited |
| `Context.wait_for_event(HumanResponseEvent, waiter_event=InputRequiredEvent(...), timeout=2000)` ; events `InputRequiredEvent`, `HumanResponseEvent` | core >=0.11.14 ("Workflows + Human In The Loop Dedicated Support (#16220)"), exported from `llama_index.core.workflow` | opt-in only: nothing in `FunctionAgent`/`ReActAgent`/`CodeActAgent` asks for approval before a tool call; HITL needs a user-written step or a tool that does `ctx.wait_for_event` ("fix: resuming AgentWorkflow from ctx during hitl (#18844)") |
| `FunctionTool.from_defaults(return_direct=True)` / `QueryEngineTool(return_direct=True)` | core >=0.10.x | default False; True returns tool output as the final answer, skipping the LLM |
| `llm.complete/chat` timeouts: per integration (`OpenAI(timeout=60.0, max_retries=3)`), `request_timeout` in Ollama etc. | integration-specific | not read |
| `verbose=False` everywhere | | |

There is no sandbox, approval gate, spend cap or allowlist of tools in core LlamaIndex; every guard above is a loop/time limit.
Legacy `OpenAIAgent`/`ReActAgent` step loops have no wall-clock timeout.

## 5. Removed or renamed APIs

| API | Change | Version |
|---|---|---|
| single `llama_index` namespace | split into `llama_index.core` + integration packages; `ServiceContext` deprecated (removed from experimental in 0.2.0, `Settings` replaces it) | 0.10.0 |
| `llama_index.query_engine.PandasQueryEngine`, `PandasInstructionParser` | moved to `llama_index.experimental...` (core stub raises) | core 0.10.30 |
| legacy agents: `FunctionCallingAgent`, old `ReActAgent`, `AgentRunner`, step workers, `OpenAIAgent`, `StructuredAgentPlanner` | removed; use `FunctionAgent`, `ReActAgent` (workflow), `CodeActAgent`, `AgentWorkflow` | core 0.13.0 (deprecated marker 0.12.44) |
| `QueryPipeline` | removed | core 0.13.0 |
| `index.as_chat_engine()` default | `CondensePlusContextChatEngine`; agent chat engines (`chat_mode="react"/"openai"/"best"`) removed | core 0.13.0 |
| `AgentWorkflow` | introduced (`llama_index.core.agent.workflow`) | core 0.12.12 |
| `Workflow.send_event`, `Workflow.stream_events`, stepwise run, checkpointer, sub-workflows | removed | core 0.14.0 (workflows 2.0) |
| `JsonPickleSerializer` | renamed `PickleSerializer` upstream; both names exported in 0.14.26 | 0.12.4x |
| `download_loader`, `llama_index.download` | removed with the 0.10 split (hub readers become pip packages) | 0.10.0 |

## 6. Framework-specific rules

1. `PandasQueryEngine`/`PandasInstructionParser` constructed anywhere (any module path above): flag as LLM-driven `eval`/`exec`; critical when the query is user-derived; versions legacy..latest. On core >=0.10.30 the import is also a runtime error.
2. `CodeInterpreterToolSpec` (or `.to_tool_list()` of it) given to an agent: flag as unsandboxed `subprocess` with model-written code; all versions.
3. `DatabaseToolSpec` with `load_data` exposed (default `spec_functions`): raw model-controlled SQL; flag unless `to_tool_list(spec_functions=["list_tables","describe_tables"])`.
4. `NLSQLTableQueryEngine`/`SQLTableRetrieverQueryEngine`/`NLSQLRetriever(sql_only=False)`/`SQLDatabase.run_sql` fed model text: executes model SQL; flag when the engine URL is not evidently read-only; all versions.
5. `RequestsToolSpec` in an agent's tools: model-chosen URL (SSRF, credential forwarding via `domain_headers`); all versions.
6. `FunctionTool.from_defaults(fn)` / plain callables whose `fn` reaches a known sink (`subprocess`, `eval`, `open`, `requests.get`, SQL execute) with a model-controlled parameter: ordinary taint; flag `return_direct=True` only as an output-trust note.
7. Agents (`FunctionAgent`, `ReActAgent`, `CodeActAgent`, `AgentWorkflow`) with tools that have side effects and no HITL (`ctx.wait_for_event`/`InputRequiredEvent`) in the tool body: "no approval gate", core >=0.12.x.
8. Legacy `ReActAgent.from_tools(..., max_iterations=<very large>)` / `OpenAIAgent(max_function_calls=<very large>)`, or `agent.run(max_iterations=...)` above 20 with no `timeout`: unbounded loop cost.
9. `AgentWorkflow`/`FunctionAgent` constructed without `timeout` AND `run` without `max_iterations` on core <0.12.47: no loop cap at all.
10. `CodeActAgent(code_execute_fn=f)`: taint `code` into `f`; flag if `f` is `exec`/`subprocess` based.
11. `Context.from_dict(..., serializer=JsonPickleSerializer())`/`PickleSerializer` or `ObjectIndex.from_persist_dir` on untrusted data: unpickle; flag.
12. `SimpleDirectoryReader(input_dir=<tainted>)`, web readers with tainted URL list (`SimpleWebPageReader.load_data(urls)`): path traversal / SSRF; timeouts only from readers-web (core 0.12.52 era).
13. Retrieved `Document`/`NodeWithScore` text or `Response.response` used as a prompt for a second LLM or tool-argument: indirect injection chain; `query_engine.query(...).response` passed into `eval`, shell, SQL is a source-to-sink flow.
14. Legacy `download_loader(...)`: runtime hub code download; version <0.10.
15. `llama_index.core.query_engine.PandasQueryEngine` on core >=0.10.30 or `llama_index.query_engine` import on core >=0.10: broken-import hint (version mismatch), not a vulnerability.

## YAML sketch (spec entries)

```yaml
sources:
  - fn: [llama_index.core.llms.LLM.complete, llama_index.core.llms.LLM.chat, llama_index.core.llms.LLM.predict]
    versions: ">=0.10"
    kind: model_output
  - fn: [llama_index.llms.OpenAI.complete, llama_index.llms.OpenAI.chat]
    versions: "<0.10"
    kind: model_output
  - fn: [llama_index.core.base.base_query_engine.BaseQueryEngine.query, llama_index.core.chat_engine.types.BaseChatEngine.chat]
    attr: response
    versions: ">=0.10"
    kind: model_output
  - fn: [llama_index.core.agent.workflow.FunctionAgent.run, llama_index.core.agent.workflow.AgentWorkflow.run]
    versions: ">=0.12.12"
    kind: model_output
  - fn: [llama_index.core.readers.SimpleDirectoryReader.load_data, llama_index.readers.web.SimpleWebPageReader.load_data]
    kind: external_content
  - fn: llama_index.core.base.base_retriever.BaseRetriever.retrieve
    kind: external_content
tool_decorators:
  - ctor: llama_index.core.tools.FunctionTool.from_defaults
    versions: ">=0.10"
    tool_fn_arg: fn
  - ctor: llama_index.tools.FunctionTool.from_defaults
    versions: "<0.10"
    tool_fn_arg: fn
  - ctor: llama_index.core.tools.tool_spec.base.BaseToolSpec.to_tool_list
    versions: ">=0.10"
sinks:
  - fn: [llama_index.experimental.query_engine.PandasQueryEngine, llama_index.query_engine.PandasQueryEngine, llama_index.core.query_engine.PandasQueryEngine]
    versions: ">=0.1 <=0.10.25 || experimental"
    kind: code_exec
    severity: high
  - fn: llama_index.tools.code_interpreter.CodeInterpreterToolSpec.code_interpreter
    kind: code_exec
    param: code
  - fn: llama_index.tools.database.DatabaseToolSpec.load_data
    kind: sql
    param: query
  - fn: [llama_index.core.indices.struct_store.NLSQLTableQueryEngine, llama_index.core.utilities.sql_wrapper.SQLDatabase.run_sql]
    kind: sql
  - fn: llama_index.tools.requests.RequestsToolSpec.get_request
    kind: ssrf
    param: url
  - fn: [llama_index.core.workflow.JsonPickleSerializer, llama_index.core.workflow.PickleSerializer]
    kind: deserialization
limits:
  - fn: llama_index.core.agent.ReActAgent.from_tools
    versions: "<0.13"
    param: max_iterations
    default: 10
  - fn: llama_index.core.agent.workflow.FunctionAgent.run
    versions: ">=0.12.47"
    param: max_iterations
    default: 20
  - fn: llama_index.core.workflow.Workflow
    param: timeout
    default: {">=0.10.6x <0.14": 10.0, ">=0.14": 45.0}
approvals:
  - event: [llama_index.core.workflow.InputRequiredEvent, llama_index.core.workflow.HumanResponseEvent]
    versions: ">=0.11.14"
removed:
  - api: llama_index.core.agent.OpenAIAgent
    versions: ">=0.13.0"
  - api: llama_index.core.query_engine.PandasQueryEngine
    versions: ">=0.10.30"
    use: llama_index.experimental.query_engine.PandasQueryEngine
```

## Unverified

- CVE ids and exact fixed versions of `safe_exec`/`safe_eval` bypasses and other advisories (from memory only, not in changelog); check GitHub Security Advisories before citing.
- core 0.10.26-0.10.29, 0.11.x, 0.12.1-0.12.46 and 0.13.x were not downloaded; ranges come from the changelog.
- `OpenAI(timeout=...)` defaults and other LLM-integration timeouts; MCP tools; `RetrieverTool`; `ToolOutput` raw types.
- `llama-index-experimental` 0.2.0/0.3.3 not diffed against 0.1.3/0.5.4 (path mismatch in my tooling); 0.1.3 and 0.5.4 are identical in `exec_utils.py`.
