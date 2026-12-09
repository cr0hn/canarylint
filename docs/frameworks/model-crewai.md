# Security model: CrewAI (crewai, crewai-tools), versioned

Scope: static analysis of agent APPLICATIONS built on CrewAI, not the framework.
Method: PyPI wheels read as source, never imported (2026-12-07). crewai 0.11.2, 0.28.8,
0.51.1, 0.55.2, 0.60.0, 0.70.1, 0.80.0, 0.100.1, 0.140.0, 0.203.2, 1.0.0, 1.13.0, 1.14.0,
1.15.0, 1.15.20, 1.15.35, 1.15.50; crewai-tools 0.0.15, 0.2.6, 0.8.3, 0.25.8, 0.76.0, 1.5.0,
1.13.0, 1.14.0, 1.15.50 (zip-listing presence checks on more). Latest on PyPI: 1.15.50.
Tags: [V] verified in source, [P] presence checked by file listing only, [U] not verified.
Evidence (verbatim excerpts): the raw excerpts (not published), cited as E:<file>.

## 0. Version map

| Era | crewai | crewai-tools | Notes |
|---|---|---|---|
| A | 0.1 - 0.30 | 0.0.x - 0.2.x | langchain tools; `kickoff() -> str`; delegation on by default |
| B | 0.51 - 0.203 | 0.8 - 0.76 | `crewai.tools.BaseTool` / `@tool`; `CrewOutput`; Docker code execution |
| C | 1.0 - 1.13 | 1.0 - 1.13 | same surface, adds `guardrail`, `input_files`; CodeInterpreterTool still shipped |
| D | 1.14 - 1.15.50 | 1.14 - 1.15.50 | CodeInterpreterTool removed; path/URL sandboxing in tools; approval list |

Import roots: `crewai` (Agent, Task, Crew, Process, Flow, LLM), `crewai.tools` (BaseTool, tool),
`crewai_tools` (shipped tools). Agent module moved: `crewai.agent` (<= 1.0.0) to
`crewai.agent.core` (1.15.50, re-exported from `crewai`) [V].

## 1. Tool definitions and model-controlled parameters

- `@crewai.tools.tool` (decorator) [V 0.80.0+]: function becomes a `BaseTool`; requires a
  docstring and type annotations (raises `ValueError` otherwise; E:tool-definitions). All
  parameters of the decorated function are model-controlled (schema built from annotations).
- `crewai.tools.BaseTool` subclass [V 0.80.0+]: model-controlled params are the fields of
  `args_schema` (a pydantic model) which are passed as keyword args to `_run(self, ...)`.
  Constructor fields of the tool (e.g. `base_dir`, `unsafe_mode`, `file_path`) are
  developer-controlled. `_run` signature `**kwargs` means every schema field.
- Other BaseTool knobs (1.15.50 [V]): `result_as_answer: bool` (tool output becomes the final
  answer verbatim, skipping the LLM), `cache_function` (default caches by args), Crew-level
  `cache` (see section 4).
- Pre-0.80 [V]: `from crewai_tools import BaseTool, tool` (crewai-tools 0.0.15; langchain
  `Tool` compatible). Same semantics, other import path.
- Tools reach the model through `Agent(tools=[...])`, `Task(tools=[...])` (task tools override
  agent tools for that task [U]), and `Agent(allow_delegation=True)` which auto-adds two
  delegation tools (section 3).

## 2. Sources (return values that are model output or external content)

| API | Versions | Returns |
|---|---|---|
| `Crew.kickoff(inputs=None)` | 0.11 - 0.30: `str` ; 0.51+ `CrewOutput` | model output; `.raw: str`, `.pydantic`, `.json_dict`, `.tasks_output: list[TaskOutput]` [V] |
| `Crew.kickoff_for_each(inputs=[...])` | 0.51+ | `list[CrewOutput]` [V 1.15.50] |
| `Crew.kickoff_async`, `kickoff_for_each_async` | 0.51+ (kickoff_async) | awaitable `CrewOutput` / list [V 1.15.50] |
| `Agent.kickoff(messages, ...)` (LiteAgent path) | 0.100+ [U exact], 1.15.50 [V] | `LiteAgentOutput` (`.raw`, `.pydantic`) |
| `TaskOutput` (`.raw`, `.pydantic`, `.json_dict`) | 0.51+ | model output; passed to guardrails and callbacks |
| `Task(callback=...)`, `Crew(task_callback=, step_callback=)` | all | receive model output / intermediate steps |
| `Task.context=[other_task]` | all | other task's model output flows into this task's prompt (prompt injection chain) |
| Tool return values: FileReadTool, DirectoryReadTool, ScrapeWebsiteTool, ScrapeElementFromWebsiteTool, SerperDevTool, `*SearchTool` (RAG), `SeleniumScrapingTool`, `NL2SQLTool` | see section 3 | external content: files, web pages, search results, database rows |
| `ScrapeWebsiteTool` [V 1.15.50] | | prefixes text with `The following text is scraped website content:` |
| `inputs={...}` of `kickoff` | all | interpolated into task/agent `{placeholders}`; app-controlled but often user input |


## 3. Dangerous components shipped by the framework

### 3.1 CodeInterpreterTool (crewai-tools)

- Exists: 0.8.3 - 1.13.0 [V/P] (absent in 0.2.6; introduced between 0.2.6 and 0.8.3 [U exact]).
  REMOVED in 1.14.0 [P zip listing]; only `crewai_tools.aws.bedrock.code_interpreter`
  (Bedrock AgentCore toolkit) remains [P].
- Model-controlled: `code: str`, `libraries_used: list[str]` (pip names installed before run)
  (E:code-interpreter-tool).
- Safety knobs, constructor only: `unsafe_mode: bool = False` (0.25.8 - 1.13.0, [V]);
  `user_dockerfile_path`, `user_docker_base_url`, `default_image_tag` (0.76.0+).
- Behaviour by version:
  - 0.8.3: Docker only, no `unsafe_mode` [V].
  - 0.25.8: `unsafe_mode=True` runs `exec(code, {}, ...)` on the host and
    `os.system(f"pip install {library}")` for model-chosen library names (command injection) [V].
  - 0.76.0 - 1.5.0 (and up to a version before 1.13.0 [U exact]): default mode is Docker when
    `docker info` works, else FALLS BACK to `SandboxPython` restricted `exec` in the host
    process; the class docstring itself says it is escapable [V].
  - 1.13.0: fallback removed; default mode raises `RuntimeError` when Docker is missing
    ("fails closed"); `unsafe_mode=True` still host `exec` [V].
- Agent-level switch: `Agent(allow_code_execution=True, code_execution_mode="safe"|"unsafe")`
  adds `CodeInterpreterTool(unsafe_mode=(mode == "unsafe"))` via
  `Agent.get_code_execution_tools` [V 0.80.0]. `allow_code_execution` exists 0.51.1+ (default
  False); `code_execution_mode` exists 0.80.0 - 1.15.50, default `"safe"`.
  In 0.80.0 `allow_code_execution=True` calls `_validate_docker_installation` at init [V].
  In 1.15.50 both fields are `deprecated=True`, "CodeInterpreterTool is no longer available",
  `get_code_execution_tools` is a deprecated stub, init emits `DeprecationWarning` [V].
- Flag: `CodeInterpreterTool(unsafe_mode=True)` and `Agent(code_execution_mode="unsafe")` with
  `allow_code_execution=True` (crewai 0.80 - 1.13 era): arbitrary code execution on the host.
  `allow_code_execution=True` alone in safe mode is a lower-severity note (Docker boundary,
  and pre-1.13 silent sandbox fallback).

### 3.2 File tools

- `FileReadTool` [V]: 0.2.6: `file_path` arg unrestricted. 0.76.0: `file_path` model-controlled
  at runtime, no confinement. 1.15.50: runtime paths must resolve inside `base_dir` (cwd by
  default); a constructor `file_path` is allowed outside it (E:file-dir-scrape-nl2sql-tools).
  Confinement introduced with `crewai_tools.security.safe_path` in 1.14.0 [P].
- `FileWriterTool` [V]: model-controlled `filename`, `content`, `directory`, `overwrite`.
  0.76.0: `os.path.join(directory, filename)`, `os.makedirs`, no confinement (path traversal,
  arbitrary overwrite when `overwrite` true). 1.15.50: confined to `base_dir` (default cwd);
  `FileWriterTool(base_dir="/")` widens it deliberately; `overwrite` default False.
- `DirectoryReadTool` [V 1.15.50]: runtime `directory` passed through
  `validate_directory_path`; earlier versions list any directory (0.76.0 [U: not read]).
- Others with model-controlled paths/URLs: `DirectorySearchTool`, `PDFSearchTool`,
  `TXTSearchTool`, `JSONSearchTool`, `CSVSearchTool`, `DOCXSearchTool`, `XMLSearchTool`.

### 3.3 Web scraping / network tools

- `ScrapeWebsiteTool`, `ScrapeElementFromWebsiteTool`, `SeleniumScrapingTool`,
  `WebsiteSearchTool`, `YoutubeVideoSearchTool`, `SerperScrapeWebsiteTool`,
  `FirecrawlScrapeWebsiteTool`, `ScrapflyScrapeWebsiteTool`, `JinaScrapeWebsiteTool`,
  `SpiderTool`, `BrowserbaseLoadTool`: model-controlled `website_url` (or `url`).
- 1.15.50 `ScrapeWebsiteTool` uses `crewai_tools.security.safe_requests.safe_get` which
  "validates each redirect target"; earlier versions used plain `requests` [U: 0.76.0 not read
  for this tool]. SSRF protection exists only in the safe_get era (1.14.0+ [P]).

### 3.4 NL2SQLTool

- Model-controlled: `sql_query: str` executed against constructor `db_uri` (0.76.0 [V]).
  0.76.0 executes any statement and feeds the error text and table list back to the model.
- 1.15.50 [V]: `allow_dml: bool = False`; default read-only (SELECT/SHOW/DESCRIBE/EXPLAIN and
  read-only CTEs); override with `allow_dml=True` or env `CREWAI_NL2SQL_ALLOW_DML=true`.
  Introduction version in 0.76.0 - 1.15.50 [U exact].
- Flag: `NL2SQLTool(allow_dml=True)`, `NL2SQLTool(db_uri=...)` with a privileged DB user on old
  versions, and the env var.

### 3.5 Delegation tools

- `allow_delegation=True` adds "Delegate work to coworker" and "Ask question to coworker"
  tools to the agent (`crewai.tools.agent_tools`) [V 0.80.0 `get_delegation_tools`]. Default
  True in <= 0.55.2, False from 0.60.0 [V]. Any agent whose `allow_delegation` is left
  default in <= 0.55.2 can hand model-written instructions to peers (privilege laundering).
- `Process.hierarchical` with `manager_llm` / `manager_agent`: the manager delegates to all
  agents regardless of their own flag [U exact].

## 4. Approval, human-in-the-loop and limits (defaults by version)

| Setting | Where | Default by version |
|---|---|---|
| `max_iter` | `Agent` | 0.11: 15; 0.28 - 0.51: 25; 0.80 - 0.100: 20 (agent.py) overriding 25 in base_agent; 0.140+: 25 [V] |
| `max_rpm` | `Agent`, `Crew` | None (unlimited) in all versions [V] |
| `max_execution_time` | `Agent` (seconds) | None; field since 0.28.8 [V]; 1.15.50 validates and times out [V] |
| `max_retry_limit` | `Agent` | 2 (0.51.1+) [V] |
| `respect_context_window` | `Agent` | True (0.80.0+) [V] |
| `human_input` | `Task` | False; since 0.28.8 [V]. Final answer is shown to a human who can request changes (0.28.8 executor `should_ask_for_human_input`) |
| `guardrail` | `Task` | None; since 0.100.1 [V]. Callable `(TaskOutput) -> (bool, Any)`; str (LLM-judged) from 0.140.0 [V]; `guardrails=[...]` list in 1.15.50 [V] |
| `guardrail` | `Agent` | None; since 0.140.0 [V] |
| `guardrail_max_retries` | `Task`, `Agent` | 3 (0.203.2+) [V]; older `max_retries` deprecated |
| `tools_requiring_approval` | `Agent` | none; only in 1.15.50 (absent 1.15.35 [P]); tool call pauses until a person approves [V] |
| `cache` | `Crew` | True 0.28 - 1.0.0 [V]; False in 1.15.50 [V] (cache reuses tool results for identical args) |
| `memory` | `Crew` | False 0.28.8 - 1.0.0 [V]; 1.15.50: `bool | Memory | MemoryScope | MemorySlice | None` |
| `allow_delegation` | `Agent` | True <= 0.55.2; False 0.60.0+ [V] |

- `human_input=True` is the only built-in approval before 1.15.50 and it reviews the FINAL
  answer only, not individual tool calls; it blocks on stdin, so it is a no-op or hang in
  servers. Tool calls are never gated before `tools_requiring_approval`.
- Memory persistence (flag for data-retention review): era B `memory=True` creates short-term
  (chroma), long-term (SQLite, `ltm_sqlite_storage`) and entity memory under the user data
  directory (`crewai.utilities.paths.db_storage_path`), kept across runs; `mem0_storage` is an
  external service option (0.140.0 listing [V]). 1.15.50 replaces with `crewai.memory`
  unified memory (`Memory`, `MemoryScope`, `MemorySlice`) [P]. Persisted model output is
  re-injected into later prompts (memory poisoning). `Task.output_file` / `create_directory`
  write model output to a path [U: not read].

## 5. Removed or renamed APIs

| API | Change | Version |
|---|---|---|
| `from crewai_tools import BaseTool, tool` | moved to `crewai.tools` (both kept for a while) | 0.60 - 0.80 [U exact; both present 0.80 era] |
| `Crew.kickoff() -> str` | returns `CrewOutput` | 0.51.0 [V: str at 0.28.8, CrewOutput at 0.51.1] |
| `Agent.allow_delegation` default True | default False | 0.60.0 [V] |
| `crewai_tools.CodeInterpreterTool` | removed | 1.14.0 [P] |
| `Agent.allow_code_execution`, `code_execution_mode` | deprecated, no-op, removal planned for 2.0 | 1.15.50 [V]; deprecation start [U] |
| `Task.max_retries` | deprecated for `guardrail_max_retries` | 0.203.2+ [V] |
| SandboxPython fallback in CodeInterpreterTool | removed, fails closed | <= 1.13.0 [V]; exact version [U] |
| `crewai.agent` module | `crewai.agent.core` package (still `from crewai import Agent`) | 1.15.x [V] |

## 6. Framework-specific rules worth adding

1. `CodeInterpreterTool(unsafe_mode=True)` or `Agent(allow_code_execution=True,
   code_execution_mode="unsafe")`: host exec of model code; crewai-tools 0.25 - 1.13.
2. `CodeInterpreterTool()` / `allow_code_execution=True` pinned to crewai-tools 0.76 - 1.5.x:
   silent fallback to an escapable in-process sandbox when Docker is down.
3. `FileWriterTool()` / `FileReadTool()` / `DirectoryReadTool()` in an agent with web or user
   input and crewai-tools < 1.14.0: model-chosen paths, no confinement; >= 1.14.0 flag only
   `base_dir` set to `/` or a broad path.
4. `NL2SQLTool` with a non-readonly DB user, or `allow_dml=True`, or version < read-only era.
5. Untrusted-content tool (Scrape*, Serper, RAG search) + file/SQL/code tool in the same agent
   or crew: indirect prompt injection reaches a dangerous sink.
6. `allow_delegation=True` (or default in crewai <= 0.55) on an agent that has dangerous tools
   or reads untrusted content, or `Process.hierarchical`.
7. `Task(human_input=True)` / `input()` in server code: gate is stdin, not an approval API;
   do not count it as an approval for tool calls.
8. Missing `max_rpm` / `max_execution_time` on agents with tools (low severity).
9. Guardrail absence on tasks whose `.raw` flows to a sink; a `guardrail` that always returns
   `(True, result)` is not a guardrail.
10. `Crew(cache=True)` with state-mutating or live-data tools (framework docs warn).
11. `Agent(tools_requiring_approval=[...])` present => treat those tools as gated (1.15.50).

## 7. YAML spec sketch

```yaml
frameworks:
  crewai:
    packages: [crewai, crewai_tools]
    tools:
      - {decorator: crewai.tools.tool, versions: ">=0.80", params: model}
      - {base: crewai.tools.BaseTool, versions: ">=0.80", params_from: args_schema}
      - {decorator: crewai_tools.tool, versions: "<0.80", params: model}
    sources:
      - {call: crewai.Crew.kickoff, versions: ">=0.11", output: model}
      - {call: crewai.Crew.kickoff_for_each, versions: ">=0.51", output: model}
      - {call: crewai.Crew.kickoff_async, versions: ">=0.51", output: model}
      - {call: crewai.Agent.kickoff, versions: ">=1.0", output: model}
      - {attr: [raw, json_dict, pydantic, tasks_output], on: [CrewOutput, TaskOutput, LiteAgentOutput]}
    dangerous_components:
      - {class: crewai_tools.CodeInterpreterTool, versions: ">=0.8,<1.14", kind: code_exec,
         params: [code, libraries_used], unsafe_if: {unsafe_mode: true}}
      - {class: crewai.Agent, versions: ">=0.51,<1.14", kind: code_exec,
         unsafe_if: {allow_code_execution: true, code_execution_mode: "unsafe"}}
      - {class: crewai_tools.FileWriterTool, versions: ">=0.8,<1.14", kind: file_write, params: [filename, directory, content]}
      - {class: crewai_tools.FileWriterTool, versions: ">=1.14", kind: file_write, safe_if: base_dir_unset}
      - {class: crewai_tools.FileReadTool, versions: "*", kind: file_read, params: [file_path]}
      - {class: crewai_tools.DirectoryReadTool, versions: "*", kind: file_read, params: [directory]}
      - {class: [crewai_tools.ScrapeWebsiteTool, crewai_tools.SeleniumScrapingTool, crewai_tools.ScrapeElementFromWebsiteTool],
         versions: "*", kind: network_fetch, params: [website_url], returns: external_content}
      - {class: crewai_tools.NL2SQLTool, versions: "*", kind: sql, params: [sql_query], unsafe_if: {allow_dml: true}}
    approvals:
      - {field: crewai.Agent.tools_requiring_approval, versions: ">=1.15.50"}
      - {field: crewai.Task.human_input, versions: ">=0.28.8", scope: final_answer_only}
      - {field: crewai.Task.guardrail, versions: ">=0.100", default: null}
      - {field: crewai.Agent.guardrail, versions: ">=0.140", default: null}
    limits:
      - {field: crewai.Agent.max_iter, defaults: {"0.11": 15, "0.28-0.51": 25, "0.80-0.100": 20, ">=0.140": 25}}
      - {field: crewai.Agent.max_rpm, default: null}
      - {field: crewai.Agent.max_execution_time, versions: ">=0.28.8", default: null}
      - {field: crewai.Agent.allow_delegation, defaults: {"<=0.55": true, ">=0.60": false}}
      - {field: crewai.Crew.memory, defaults: {"<=1.0": false}}
      - {field: crewai.Crew.cache, defaults: {"<=1.0": true, "1.15": false}}
    removed:
      - {symbol: crewai_tools.CodeInterpreterTool, removed_in: "crewai-tools 1.14.0"}
      - {symbol: crewai.Agent.code_execution_mode, deprecated_in: "1.15.50"}
```

## 8. Unverified

- Exact versions: CodeInterpreterTool intro (0.2.6 to 0.8.3), sandbox-fallback removal (1.5.0 to
  1.13.0), NL2SQL read-only mode (0.76.0 to 1.15.50), `tools_requiring_approval` (1.15.35 to
  1.15.50), allow_code_execution deprecation start.
- Not read: Task.tools override semantics, hierarchical manager delegation, `output_file`,
  MCP tool params, executor-side `human_input` in 1.x, DirectoryReadTool and scrape tools in
  0.76.0, GitHub release notes (no changelog fetched; all claims from wheels).
