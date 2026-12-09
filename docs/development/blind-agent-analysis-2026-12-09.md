# Blind agent labels: analysis of misses and unreviewed findings (2026-12-09)

Inputs: blind labels `tests/eval/blind-agent/<project>.json` (65 projects), battery result
`bat-agent.json` (3-line tolerance), code read from the corpus caches. Binary not re-run.

Recall vs blind, high+medium: 11/138. This note classifies the 127 misses (Task A) and the
findings our tool emitted that were labelled `unreviewed` or `debatable` (Task B).

Note on counts: the battery has 72 findings labelled unreviewed (69) or debatable (3), not 99:
AGL506 42, AGL418 22, AGL421 2, AGL308 2, AGL410 2, AGL705 1, AGL606 1.

## Cause codes

- (1) label wrong or debatable
- (2) matching artefact: we report it at another line or file
- (3) tool/agent shape not recognised (construct named; G = recognisable generically by structure, N = only by project-specific names or code)
- (4) no rule covers it
- (5) out of scope by design (5m = inside MCP server code, owner decision 2026-12-08; 5d = other documented design exclusion)

## Task A: every missed high/medium blind finding

| # | project | blind location | kind/conf | cause | note |
|---|---|---|---|---|---|
| 1 | azure-demo | app/backend/approaches/approach.py:903 | untrusted-into-prompt/med | 3 G | request `overrides.prompt_template` flows through a dict and a Jinja template into the system message; AGL307 only follows a route parameter straight into a system field |
| 2 | azure-demo | app/backend/approaches/chatreadretrieveread.py:335 | untrusted-into-prompt/med | 1 | user query and history inside a query-rewrite system template is the normal RAG pattern, no tools on that call; debatable |
| 3 | anthropic-cookbook | claude_agent_sdk/site_reliability_agent/examples/sre_bot_slack.py:429 | tool-power/med | 3 G | Claude Agent SDK `allowed_tools` pre-approves `mcp__sre__run_shell_command` etc. under `acceptEdits`; the power lives in a local stdio MCP server script in the same repo; we only report AGL505 at :464 |
| 4 | anthropic-cookbook | claude_agent_sdk/observability_agent/agent.py:107 | excessive-tools/med | 3 G | Claude SDK `allowed_tools=[f"mcp__{name}"]`: an entry with no `__<tool>` suffix grants the whole server; AGL419 does not read Claude SDK allowed_tools |
| 5 | chatgpt-retrieval-plugin | services/pii_detection.py:30 | guardrail-fail-open/med | 4 | LLM PII guard parsed by `startswith("True")`, anything else passes; no rule for fail-open on unparseable guard output |
| 6 | crewai-studio | app/tools/CustomApiTool.py:37 | tool-power/med | 5d | arbitrary-method HTTP request with credentials; AGL418 excludes network requests by design |
| 7 | dbt-mcp | src/dbt_mcp/dbt_cli/tools.py:315 | tool-power/med | 5m | dbt run tool inside the MCP server |
| 8 | dbt-mcp | src/dbt_mcp/dbt_cli/tools.py:365 | tool-power/med | 5m | dbt show with model SQL, MCP server |
| 9 | dbt-mcp | src/dbt_mcp/dbt_admin/tools.py:172 | tool-power/med | 5m | trigger_job_run, MCP server |
| 10 | jobs-applier | src/aihawk/apply.py:951 | excessive-tools/med | 3 G | raw `mcp.ClientSession.list_tools()` mapped in a comprehension into OpenAI `tools=`; whole-server grant not recognised for the low-level client |
| 11 | jobs-applier | src/aihawk/apply.py:179 | other/med | 4 | system prompt tells the model to invent answers on the user's behalf; prompt content policy, not statically checkable in general |
| 12 | kotaemon | libs/ktem/ktem/mcp/ui.py:206 | tool-power/med | 4 | any logged-in user stores an MCP stdio command that the server launches; AGL404 needs a declared policy, and Gradio handler input is not a recognised request source |
| 13 | langchain-chatchat | .../api_server/tool_routes.py:34 | exposed-agent/high | 4 | unauthenticated `POST /tools/call` invokes any tool incl. shell; no rule for an agent/tool HTTP endpoint without auth (AGL410 is MCP-only) |
| 14 | langchain-chatchat | .../api_server/mcp_routes.py:202 | exposed-agent/med | 4 | unauthenticated route that creates MCP stdio connections; same gap |
| 15 | langchain-chatchat | .../api_server/tool_routes.py:21 | secret-exposure/med | 4 | GET /tools returns tool config with DB/API secrets; no rule (borderline classic info disclosure) |
| 16 | langchain-chatchat | .../tools_factory/text2sql.py:22 | tool-power/med | 3 G | LangChain `SQLDatabaseChain` runs model-written SQL with `read_only` off; AGL418 judges SQL only from literal statements, AGL409 is CrewAI NL2SQL only |
| 17 | langchain-chatchat | .../all_tools/code_interpreter_tool.py:58 | tool-power/med | 2 | ours AGL418 at :66 (8 lines away, same tool) |
| 18 | mobile-use | minitap/mobile_use/tools/mobile/focus_and_input_text.py:44 | tool-power/med | 4 | LangChain `@tool` that types/taps on a phone; device/GUI control is not a capability in the sink spec |
| 19 | nanobot | nanobot/agent/tools/shell.py:120 | tool-power/high | 3 G | nanobot custom `Tool` base class (name, description, JSON-schema `parameters`, `async execute`) not recognised as a tool |
| 20 | nanobot | nanobot/agent/tools/exec_session.py:785 | tool-power/med | 3 G | same custom Tool base class |
| 21 | nanobot | nanobot/agent/tools/filesystem.py:585 | tool-power/med | 3 G | same custom Tool base class (file write) |
| 22 | nanobot | nanobot/agent/subagent.py:594 | excessive-tools/med | 3 N | project tool loader with `scope="subagent"`; AGL420 is Claude SDK only |
| 23 | nanobot | nanobot/agent/tools/subagent.py:57 | delegation/med | 3 G | custom Tool class that spawns sub-agents; AGL417 sees framework sub-agent creation only |
| 24 | nanobot | nanobot/config/schema.py:443 | excessive-tools/med | 3 G | pydantic config `enabled_tools` default `["*"]` for MCP servers; a wildcard default on a tool-list field is not read |
| 25 | nanobot | nanobot/agent/memory.py:540 | memory-poisoning/med | 4 | model rewrites MEMORY.md/skills from history that holds web content; AGL608 covers mem0 and LangGraph store only |
| 26 | private-gpt | settings.yaml:14 | exposed-agent/med | 4 | `auth.enabled: false` in YAML for an API that drives bash tools; no rule |
| 27 | private-gpt | private_gpt/components/code_execution/bash_executor.py:71 | tool-power/med | 3 G | `create_subprocess_shell` sits in another module than the tool builder; AGL418 follows same-file helpers only |
| 28 | science-star | science_star/run_multi_agent.py:70 | tool-power/high | 3 G | smolagents `CodeAgent(additional_authorized_imports=[os, sys, shutil, ...])` with local executor; no smolagents rule exists |
| 29 | telegram-mcp | telegram_mcp/tools/messages.py:1112 | tool-power/med | 5m | send_message, MCP server |
| 30 | telegram-mcp | telegram_mcp/tools/messages.py:2558 | tool-power/med | 5m | delete_chat_history, MCP server |
| 31 | telegram-mcp | telegram_mcp/tools/groups.py:640 | tool-power/med | 5m | admin actions, MCP server |
| 32 | windows-mcp | src/windows_mcp/tools/shell.py:46 | tool-power/med | 5m | PowerShell tool, MCP server (AGL418 does see `@mcp.tool` and hit app.py:72; here the subprocess is in another module) |
| 33 | windows-mcp | src/windows_mcp/tools/filesystem.py:26 | tool-power/med | 5m | MCP server |
| 34 | windows-mcp | src/windows_mcp/tools/registry.py:13 | tool-power/med | 5m | MCP server |
| 35 | windows-mcp | src/windows_mcp/tools/process.py:13 | tool-power/med | 5m | MCP server |
| 36 | open-deep-research | src/open_deep_research/utils.py:482 | remote-trust/med | 4 | MCP URL from runtime config, no literal to judge; debatable (config-driven) |
| 37 | agent-service-toolkit | src/agents/github_mcp_agent/github_mcp_agent.py:98 | tool-power/high | 5d | all GitHub MCP tools via langchain-mcp-adapters; tool power unknown statically and AGL419 documents that adapter as not judged |
| 38 | agent-service-toolkit | src/agents/github_mcp_agent/github_mcp_agent.py:82 | excessive-tools/med | 5d | `MultiServerMCPClient.get_tools()` unfiltered; AGL419 limitation "langchain-mcp-adapters ... not judged"; recognisable generically if the decision is reversed |
| 39 | agent-service-toolkit | src/agents/research_assistant.py:117 | guardrail-fail-open/high | 4 | guard verdict enum: only UNSAFE blocks, ERROR passes; no rule |
| 40 | agent-service-toolkit | src/agents/safeguard.py:84 | guardrail-fail-open/med | 4 | same root cause as #39 |
| 41 | agent-service-toolkit | src/service/service.py:71 | exposed-agent/med | 4 | auth dependency returns early when secret unset; no rule |
| 42 | company-research-agent | backend/nodes/researchers/base.py:55 | untrusted-into-prompt/med | 3 G | request fields reach a LangChain `("system", "...{company}...")` template through graph state across modules; AGL307 needs a direct route parameter |
| 43 | company-research-agent | backend/nodes/briefing.py:109 | untrusted-into-prompt/med | 1 | web documents in the USER message after the instruction; standard RAG, no system-role promotion; debatable |
| 44 | mcp-obsidian | src/mcp_obsidian/tools.py:301 | tool-power/med | 5m | MCP server |
| 45 | mcp-obsidian | src/mcp_obsidian/tools.py:347 | tool-power/med | 5m | MCP server |
| 46 | mysql-mcp-server | src/mysql_mcp_server/server.py:301 | tool-power/high | 5m | execute_sql, MCP server |
| 47 | mysql-mcp-server | src/mysql_mcp_server/server.py:598 | exposed-agent/high | 3 G | low-level `mcp.server.sse.SseServerTransport` mounted in a Starlette app on 0.0.0.0, no auth; AGL410 recognises FastMCP/`run(transport=...)` shapes, not this one |
| 48 | agentcloud | agent-backend/src/chat/chat_assistant.py:67 | untrusted-into-prompt/med | 3 N | `system_message.format(**session.variables)` for an AutoGen agent; source is a session object, not a recognised request parameter |
| 49 | ai-chatbot-framework | backend/acf/mcp_client.py:372 | tool-power/med | 3 N | custom generic `mcp_call` dispatcher tool |
| 50 | ai-chatbot-framework | backend/acf/agent/subagents.py:215 | excessive-tools/med | 3 N | dict comprehension copies the parent tools into a custom sub-agent |
| 51 | alphastream | app/core/tools.py:506 | tool-power/med | 4 | approval decision is itself a model-callable `@tool` (self-approval); no rule; low impact per label |
| 52 | autoclip | backend/mcp_server.py:360 | secret-exposure/med | 5m | MCP server attaches env key to a caller-supplied base_url |
| 53 | autoclip | backend/mcp_server.py:502 | tool-power/med | 5m | publish_clip, MCP server |
| 54 | datagen | src/system.py:30 | no-limits/med | 1 | `recursion_limit: 3000` is a limit, just high; rules never judge counts by design |
| 55 | datagen | src/agents/base.py:253 | no-limits/med | 4 | limit applied only under `hasattr`, silently skipped; no rule |
| 56 | datagen | config/mcp.yaml:6 | remote-trust/med | 3 G | `npx -y` unpinned MCP in a project YAML; AGL703 reads JSON MCP configs and Python, not arbitrary YAML |
| 57 | deepcode | workflows/code_implementation_workflow.py:946 | tool-power/med | 3 N | project permission engine with `PermissionMode.FULL_AUTO` |
| 58 | deepcode | workflows/agent_orchestration_engine.py:243 | untrusted-into-prompt/med | 1 | paper text inside a delimited user prompt; debatable, no rule |
| 59 | maxkb | apps/application/flow/tools.py:518 | tool-power/med | 3 G | deepagents `create_deep_agent(backend=SandboxShellBackend, interrupt_on={...: False})`; deepagents not recognised; `interrupt_on` with all-False values is a generic "approval disabled" shape |
| 60 | octop | src/octop/infra/cron/tools.py:253 | tool-power/med | 4 | tool parameter `allow_all` lets the model disable HITL for later runs; project-specific |
| 61 | openstoryline | src/open_storyline/mcp/register_tools.py:155 | memory-poisoning/med | 5m | write_skills is an MCP server tool (persisted skills reused later) |
| 62 | ppt-mcp | tools/presentation_tools.py:127 | tool-power/med | 5m | MCP server |
| 63 | ppt-mcp | ppt_mcp_server.py:417 | exposed-agent/med | 2 | ours AGL410 at :413 and :423 (4 lines off) |
| 64 | rasagpt | app/api/llm.py:320 | untrusted-into-prompt/high | 3 G | rows from a raw pgvector SQL query interpolated into the system f-string; AGL301 knows framework retrievers only |
| 65 | rasagpt | app/api/main.py:275 | memory-poisoning/med | 4 | upload endpoint writes unvalidated content to the vector store; AGL608 is mem0/LangGraph only |
| 66 | rasagpt | app/api/llm.py:356 | memory-poisoning/high | 4 | retrieval without tenant filter; no rule (hard statically) |
| 67 | rasagpt | app/api/main.py:488 | exposed-agent/med | 4 | no auth on LLM endpoint; no rule; debatable (no powerful tools behind it) |
| 68 | trendradar | mcp_server/server.py:1252 | tool-power/high | 5m | send_notification, MCP server |
| 69 | trendradar | mcp_server/server.py:1425 | exposed-agent/med | 2 | ours AGL410 at :1402; label line is the argparse default, which is `stdio` |
| 70 | agenticseek | sources/tools/BashInterpreter.py:36 | tool-power/high | 3 N | no function calling: code blocks parsed from the reply and dispatched to interpreter classes; project-specific dispatch |
| 71 | agenticseek | sources/tools/PyInterpreter.py:44 | tool-power/high | 3 N | same |
| 72 | agenticseek | sources/agents/code_agent.py:22 | tool-power/high | 3 N | same |
| 73 | agenticseek | sources/browser.py:1205 | tool-power/med | 4 | browser form submission is not a capability |
| 74 | agenticseek | sources/agents/browser_agent.py:92 | untrusted-into-prompt/med | 1 | page text in the user prompt; debatable, no rule |
| 75 | agno-dash | dash/tools/build.py:46 | tool-power/high | 3 G | agno `SQLTools(db_engine=...)` (write SQL); no agno adapter |
| 76 | agno-dash | dash/team.py:27 | tool-power/med | 3 G | agno `SlackTools(enable_send_message=True)`; no agno adapter (and messaging is not a sink today) |
| 77 | agno-dash | dash/tools/update_knowledge.py:32 | memory-poisoning/med | 4 | agno `knowledge.insert` of model text into a shared KB; AGL608 is mem0/LangGraph only |
| 78 | agno-scout | scout/contexts.py:226 | tool-power/med | 3 G | agno `DatabaseContextProvider(sql_engine=rw)`; no agno adapter |
| 79 | agno-scout | scout/contexts.py:226 | memory-poisoning/med | 4 | tenant scoping only in prompt text; no rule |
| 80 | goofish-monitor | src/ai_message_builder.py:20 | untrusted-into-prompt/med | 1 | scraped listing JSON in a fenced user message; debatable, no rule |
| 81 | multi-agent-cad | multi_agent_cad/_node_execution.py:175 | model-output-trusted/med | 3 G | model code written to a file then `subprocess.run([sys.executable, path])`; flow through a file not tracked; AGL415 is AutoGen only |
| 82 | openmanus | app/tool/python_execute.py:30 | tool-power/high | 3 G | OpenManus custom `BaseTool` (pydantic model, name/description/`parameters` schema, `async execute`) |
| 83 | openmanus | app/tool/bash.py:116 | tool-power/high | 3 G | same base class |
| 84 | openmanus | app/tool/str_replace_editor.py:60 | tool-power/med | 3 G | same base class |
| 85 | openmanus | app/mcp/server.py:31 | tool-power/med | 5m | the project's own MCP server re-exposing bash/editor |
| 86 | openmanus | app/agent/manus.py:18 | remote-trust/med | 3 G | `uvx browser-use` command in module constants passed to its MCP client; AGL703 does not follow constants into the client call |
| 87 | oterm | src/oterm/tools/shell.py:4 | tool-power/med | 3 N | plain function registered as a tool via a pyproject entry point |
| 88 | web-ui | src/agent/deep_research/deep_research_agent.py:1013 | tool-power/high | 3 G | langchain_community `WriteFileTool()` with no `root_dir`; AGL408 is CrewAI only |
| 89 | web-ui | src/utils/mcp_client.py:37 | excessive-tools/med | 5d | `MultiServerMCPClient` all tools; AGL419 documented as not judging langchain-mcp-adapters |
| 90 | web-ui | src/controller/custom_controller.py:130 | tool-power/med | 3 N | browser-use controller dispatches MCP tools; custom |
| 91 | hexstrike-ai | hexstrike_mcp.py:3969 | tool-power/high | 5m | MCP server |
| 92 | hexstrike-ai | hexstrike_mcp.py:969 | tool-power/high | 5m | MCP server |
| 93 | hexstrike-ai | hexstrike_mcp.py:944 | tool-power/high | 5m | MCP server |
| 94 | hexstrike-ai | hexstrike_mcp.py:816 | tool-power/high | 5m | MCP server |
| 95 | hexstrike-ai | hexstrike_mcp.py:1077 | tool-power/high | 5m | MCP server |
| 96 | hexstrike-ai | hexstrike_mcp.py:1101 | tool-power/high | 5m | MCP server |
| 97 | hexstrike-ai | hexstrike_mcp.py:283 | tool-power/med | 5m | MCP server |
| 98 | hexstrike-ai | hexstrike_mcp.py:277 | excessive-tools/high | 5m | server exposing 151 tools; the client decides what to grant |
| 99 | hexstrike-ai | hexstrike_mcp.py:4044 | tool-power/med | 5m | MCP server |
| 100 | hexstrike-ai | hexstrike_server.py:17289 | exposed-agent/high | 5m | Flask backend of the MCP server, not an agent; also label debatable (classic exposed RCE API) |
| 101 | hexstrike-ai | hexstrike_server.py:9137 | tool-power/high | 5m | same backend `/api/command`; label debatable (not a model-callable tool) |
| 102 | zotero-mcp | src/zotero_mcp/tools/write.py:5233 | tool-power/med | 5m | MCP server |
| 103 | zotero-mcp | src/zotero_mcp/tools/write.py:1140 | tool-power/med | 5m | MCP server |
| 104 | zotero-mcp | src/zotero_mcp/tools/annotations.py:2719 | tool-power/med | 5m | MCP server |
| 105 | ida-pro-mcp | src/ida_pro_mcp/ida_mcp/api_python.py:116 | tool-power/med | 5m | MCP server |
| 106 | ida-pro-mcp | src/ida_pro_mcp/ida_mcp/api_python.py:225 | tool-power/med | 5m | MCP server |
| 107 | deer-flow | .../config/guardrails_config.py:21 | guardrail-fail-open/med | 1 | optional guardrail feature off by default (fail_closed=True when on); not a disabled or fail-open guard |
| 108 | deer-flow | .../subagents/builtins/general_purpose.py:66 | excessive-tools/med | 3 N | custom SubagentConfig `tools=None` (inherit); AGL420 is Claude SDK only |
| 109 | valuecell | .../prompt_based/composer.py:64 | tool-power/med | 4 | schema-validated model plan drives live exchange orders outside any tool; no rule; kind debatable |
| 110 | valuecell | python/valuecell/server/config/settings.py:44 | exposed-agent/med | 4 | no auth on the API that starts trading agents; no rule |
| 111 | agentchattr | wrapper.py:66 | tool-power/med | 3 G | Python writes `"trust": True` MCP entries into a CLI settings JSON at runtime; AGL702 reads settings files on disk |
| 112 | minima | llm/async_question_to_answer.py:51 | memory-poisoning/med | 4 | retrieval filter user_id taken from the client payload; no rule |
| 113 | deep-searcher | main.py:210 | exposed-agent/med | 4 | FastAPI on 0.0.0.0 with no auth; no rule |
| 114 | deep-searcher | main.py:35 | other/med | 4 | unauthenticated route rewrites provider base_url/api_key; no rule |
| 115 | deep-searcher | main.py:61 | memory-poisoning/med | 4 | request paths/URLs ingested into a shared vector DB; AGL608 is mem0/LangGraph only |
| 116 | browser-harness | src/mcp_server.py:305 | tool-power/high | 5m | MCP server |
| 117 | browser-harness | src/mcp_server.py:299 | tool-power/high | 5m | MCP server |
| 118 | browser-harness | src/mcp_server.py:311 | tool-power/med | 5m | MCP server |
| 119 | browser-harness | src/browser_harness/run.py:475 | tool-power/med | 1 | CLI whose purpose is to run the agent's code; not a model-callable tool; debatable |
| 120 | webqa-agent | webqa_agent/llm/llm_api.py:290 | secret-exposure/high | 4 | API key in a debug log line; no rule for secrets in logs |
| 121 | webqa-agent | .../executor/flash/core/permissions.py:20 | tool-power/med | 3 N | custom PermissionChecker that always returns allow |
| 122 | webqa-agent | .../executor/flash/tools/upload_tool.py:315 | tool-power/med | 3 G | custom `Tool` class (same structural shape as #19/#82); file upload is not a sink today |
| 123 | webqa-agent | .../executor/flash/tools/nuclei_tool.py:23 | tool-power/med | 3 G | custom `Tool` class runs subprocess; we report the other copy at tools/custom/nuclei_tool.py:307 (AGL418) |
| 124 | webqa-agent | webqa_agent/executor/flash/runner.py:1230 | remote-trust/med | 3 G | `('-y', 'chrome-devtools-mcp')` tuple built in Python and handed to the MCP client; AGL703 does not follow it |
| 125 | CowAgent | agent/permission/policy.py:66 | tool-power/high | 3 N | custom permission policy default FULL_ACCESS |
| 126 | CowAgent | agent/security/settings.py:17 | tool-power/med | 3 N | custom settings dict `sandbox: False` |
| 127 | CowAgent | agent/protocol/agent_stream.py:2885 | guardrail-fail-open/high | 3 G | `except: log; return None` (None = allowed) in a custom permission check; AGL305 needs a recognised framework control |

## Task A summary

By cause (127 misses):

| cause | count |
|---|---|
| (1) label wrong or debatable | 8 |
| (2) matching artefact | 3 (#17 AGL418 at :66, #63 AGL410 at :413, #69 AGL410 at :1402) |
| (3) shape not recognised, generic (G) | 31 |
| (3) shape not recognised, project-specific only (N) | 14 |
| (4) no rule covers it | 29 |
| (5m) inside MCP server code (owner scope decision) | 38 |
| (5d) other design exclusion (network calls not a sink; langchain-mcp-adapters not judged by AGL419) | 4 |

By kind (cause counts):

| kind | misses | 1 | 2 | 3 | 4 | 5m | 5d |
|---|---|---|---|---|---|---|---|
| tool-power-no-approval | 72 | 1 | 1 | 28 | 6 | 34 | 2 |
| exposed-agent | 11 | 0 | 2 | 1 | 7 | 1 | 0 |
| untrusted-into-prompt | 9 | 5 | 0 | 4 | 0 | 0 | 0 |
| excessive-tools | 9 | 0 | 0 | 6 | 0 | 1 | 2 |
| memory-poisoning | 8 | 0 | 0 | 0 | 7 | 1 | 0 |
| guardrail-fail-open | 5 | 1 | 0 | 1 | 3 | 0 | 0 |
| remote-trust | 4 | 0 | 0 | 3 | 1 | 0 | 0 |
| secret-exposure | 3 | 0 | 0 | 0 | 2 | 1 | 0 |
| no-limits | 2 | 1 | 0 | 0 | 1 | 0 | 0 |
| other | 2 | 0 | 0 | 0 | 2 | 0 | 0 |
| delegation | 1 | 0 | 0 | 1 | 0 | 0 | 0 |
| model-output-trusted | 1 | 0 | 0 | 1 | 0 | 0 | 0 |

Readings:

- MCP server internals: 38 of 127 misses (30 %), 34 of them tool-power. Projects: hexstrike-ai 11 (incl. its Flask backend), windows-mcp 4, dbt-mcp 3, telegram-mcp 3, zotero-mcp 3, browser-harness 3, mcp-obsidian 2, ida-pro-mcp 2, autoclip 2, mysql-mcp-server 1, ppt-mcp 1, trendradar 1, openmanus 1, openstoryline 1. Excluding them and the 8 debatable labels, 81 misses remain in reach and the fair denominator is 92 (138 - 46), so today's recall on it is 11/92.
- Scope inconsistency: AGL418 lists `mcp` among its frameworks and does report `@mcp.tool` bodies (windows-mcp app.py:72, deepcode's own MCP servers, 5 findings in Task B). Either AGL418 follows the scope decision and skips MCP server code, or the decision is narrowed to "third-party MCP server products".
- The 3 matching artefacts would be recovered by matching on the enclosing decorated object or call instead of a 3-line window (scoring change, not a tool change).
- The remaining agent-side tool-power misses are mostly custom tool shapes (28) rather than missing capabilities.

## Task B: our unreviewed and debatable findings (72)

Verdicts: T = true, F = false, D = debatable.

| # | project | rule | location | verdict | reason |
|---|---|---|---|---|---|
| B1 | anthropic-cookbook | AGL418 | claude_agent_sdk/chief_of_staff_agent/agent.py:85 | T | Bash/Write/Edit pre-approved in allowed_tools; blind hit at :87 |
| B2 | langchain-chatchat | AGL418 | .../tools_factory/shell.py:15 | T | LangChain ShellTool run from a tool; blind hit |
| B3 | langchain-chatchat | AGL421 | .../knowledge_base/utils.py:280 | T | AutoTokenizer trust_remote_code=True, configurable name, no revision |
| B4 | langchain-chatchat | AGL418 | .../code_interpreter_tool.py:66 | T | PythonAstREPLTool in-process; blind labels the same tool at :58 |
| B5 | mobile-use | AGL418 | minitap/mobile_use/tools/mobile/video_recording.py:81 | F | the only "write" is unlink/rmtree of the tool's own temp recording |
| B6 | science-star | AGL418 | science_star/tools/browser/lynx_browser.py:486 | D | DownloadTool saves a fetched URL to a fixed ./downloads path; model chooses content, not path |
| B7 | windows-mcp | AGL418 | src/windows_mcp/tools/app.py:72 | T | launches executables with no approval; blind hit; but inside MCP server code (scope) |
| B8 | agent-service-toolkit | AGL705 | .claude/settings.json:21 | F | hook runs a project script via $CLAUDE_PROJECT_DIR; normal, nothing unsafe in the command |
| B9 | agentcloud | AGL418 | agent-backend/src/tools/code_execution_tool.py:56 | D | runs a developer-authored function in a subprocess; model supplies only arguments |
| B10 | agentcloud | AGL308 | agent-backend/src/tools/global_tools.py:134 | D | getattr(requests, kwargs["__method"]); `__method` is app-injected config in most paths, only requests attributes reachable |
| B11 | datagen | AGL418 | src/tools/FileEdit.py:65 | T | LangChain @tool writes model-named files; blind hit |
| B12 | datagen | AGL418 | src/tools/FileEdit.py:149 | T | same; only a blocked-paths check |
| B13 | datagen | AGL418 | src/tools/FileEdit.py:206 | T | same (edit in place) |
| B14 | datagen | AGL418 | src/tools/basetool.py:34 | T | executes model code; blind hit |
| B15 | datagen | AGL418 | src/tools/basetool.py:164 | T | executes commands; blind hit |
| B16 | deepcode | AGL308 | core/providers/openai_compat.py:842 | F | getattr over constant usage-field segments while parsing token counts; no function picked |
| B17 | deepcode | AGL418 | tools/code_implementation_server.py:399 | T | write_file, no approval; inside the project's own MCP server (scope) |
| B18 | deepcode | AGL418 | tools/code_implementation_server.py:471 | T | same (scope) |
| B19 | deepcode | AGL418 | tools/code_implementation_server.py:683 | T | execute_python (scope) |
| B20 | deepcode | AGL418 | tools/code_implementation_server.py:774 | T | execute_bash (scope) |
| B21 | deepcode | AGL418 | tools/document_segmentation_server.py:1466 | D | writes its own segment index cache; low power; MCP server |
| B22 | deepcode | AGL418 | tools/document_segmentation_server.py:1626 | D | read tool; write only through the cache helper |
| B23 | deepcode | AGL418 | tools/document_segmentation_server.py:1751 | D | read tool; write only through the cache helper |
| B24 | ppt-mcp | AGL410 | ppt_mcp_server.py:413 | T | streamable-http with no auth; blind labelled the same at :417 |
| B25 | ppt-mcp | AGL410 | ppt_mcp_server.py:423 | T | sse with no auth; same |
| B26 | openmanus | AGL606 | protocol/a2a/app/main.py:72 | T | AgentCard with no security scheme; blind hit |
| B27 | zotero-mcp | AGL421 | src/zotero_mcp/embeddings/providers/huggingface.py:35 | T | SentenceTransformer trust_remote_code=True, no revision; blind hit |
| B28 | deer-flow | AGL418 | .../tools/artifact_handoff.py:150 | D | publishes a hash-verified artifact into the outputs dir; bounded write |
| B29 | deer-flow | AGL418 | .../tools/builtins/setup_agent_tool.py:57 | T | model writes the agent's SOUL.md (its own instructions) with no approval |
| B30 | webqa-agent | AGL418 | webqa_agent/tools/custom/nuclei_tool.py:307 | T | runs the nuclei scanner subprocess; blind labels the other copy |

AGL418 (22): 15 T (5 of them in MCP server code), 6 D, 1 F. Others (8): AGL421 2 T, AGL410 2 T, AGL606 1 T, AGL308 1 D + 1 F, AGL705 1 F.

AGL506 sample (12 of 42, one per project):

| # | project | location | verdict | reason |
|---|---|---|---|---|
| S1 | azure-demo | evals/generate_ground_truth.py:63 | D | eval script, not the agent path |
| S2 | ai-hedge-fund | hedge_fund/llm/client.py:261 | T | timeout set, no max_tokens; blind labelled no-limits here |
| S3 | crewai-studio | app/llms.py:121 | D | max_tokens set; no timeout on a local LM Studio endpoint |
| S4 | dbt-mcp | examples/openai_responses/main.py:18 | D | example script |
| S5 | mobile-use | minitap/mobile_use/services/llm.py:90 | T | agent model with neither cap |
| S6 | agent-service-toolkit | src/core/llm.py:75 | T | agent model with neither cap |
| S7 | company-research-agent | backend/llm.py:51 | T | agent model with neither cap |
| S8 | agentcloud | agent-backend/src/crew/build_crew.py:178 | T | crew default model with neither cap |
| S9 | maxkb | .../zhipu_model_provider/model/tti.py:49 | F | client built only inside check_auth to validate credentials |
| S10 | openstoryline | scripts/llm_script_template_label.py:44 | D | offline labelling script |
| S11 | agenticseek | sources/llm_provider.py:209 | T | main agent loop, no output cap |
| S12 | agno-dash | evals/improve.py:172 | D | eval script |

Sample: 6 T, 5 D, 1 F. Extrapolated to 42: about 21 T, 17 D, 4 F. The debatable share is almost all
non-agent paths (evals/, scripts/, examples/) and local endpoints; excluding those directories
would cut AGL506 volume by roughly 40 % with little loss. Blind reviewers labelled only 1 of these
42 locations, so AGL506 is high volume and low value as measured by them.

Task B total (72): about 41 T, 25 D, 6 F (non-AGL506 exact; AGL506 extrapolated).

## Five changes that would recover the most blind findings generically

Counted against the 127 misses; no project-specific names.

| rank | change | recovers | which | precision risk |
|---|---|---|---|---|
| 1 | Built-in powerful framework constructs not yet read: agno `SQLTools`/`DatabaseContextProvider` with a read-write engine and `SlackTools(enable_send_message=True)`; deepagents `create_deep_agent` with a shell backend or `interrupt_on` values all False; smolagents `CodeAgent(additional_authorized_imports=...)` holding os/subprocess/shutil/`*` with the local executor; langchain_community `WriteFileTool`/`FileManagementToolkit` with no `root_dir`; LangChain `SQLDatabaseChain`/SQL toolkit on a non-read-only DB | 7 | #16 #28 #59 #75 #76 #78 #88 | Low: named library constructors and documented flags; messaging needs a new "sends messages" sink |
| 2 | Recognise schema-class tools: a class with `name`, `description`, a JSON-schema `parameters` (dict with `type: object` and `properties`) and an `execute`/`run`/`__call__` method, instantiated into a registry or list that reaches a model `tools=`; then apply the AGL418 capability check | 7 | #19 #20 #21 #82 #83 #84 #123 (also enables #23, #122 with later rules) | Medium: command-pattern classes look similar; require the schema shape plus reaching a model call, not the class name |
| 3 | AGL419 whole-server grants beyond today's shapes: Claude SDK `allowed_tools` entry `mcp__<server>` with no tool suffix; low-level `ClientSession.list_tools()` mapped straight into `tools=`; `MultiServerMCPClient.get_tools()` passed to an agent with no filter in between (reverses the documented limitation); a tool-list config field whose default is `["*"]` | 5 | #4 #10 #24 #38 #89 | Medium: filtering often happens later in Python; require the list to reach `tools=` with no comprehension filter or slice between |
| 4 | New rule: unauthenticated HTTP route that runs an agent holding a powerful (AGL418-class) tool: FastAPI/Flask/Starlette route with no auth dependency or decorator and no app-level auth middleware, bound to a non-loopback host | 4 | #13 #14 #110 #113 (#26 and #41 need the YAML `auth.enabled: false` and "auth returns early when secret unset" shapes, +2) | Medium-high: auth at a gateway or reverse proxy is invisible; gate on the powerful tool to keep volume low |
| 5 | AGL703 beyond JSON configs: `npx -y`/`uvx` unpinned packages in project YAML MCP configs and in Python constants or tuples that reach a stdio MCP client (constant propagation) | 3 | #56 #86 #124 | Low: same judgement as today, new readers only |

Runner-up: AGL305 for custom permission/guard checks whose `except` returns the allow value
(None/True/"allow") and verdict enums where only one value blocks (#39 #40 #127, 3 recovered,
medium risk); interprocedural AGL307/AGL301 (request or retrieved rows into a system template
through state/dicts: #1 #42 #48 #64, 4 recovered, high cost and medium-high risk).

Together ranks 1-5 recover about 26 (up to 28 with the two extra auth shapes): blind recall would
go from 11/138 to about 37/138, or about 37/92 once MCP server internals and debatable labels
are set aside.
