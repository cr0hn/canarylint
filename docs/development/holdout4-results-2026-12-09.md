# Sealed holdout4: results of the single measurement (2026-12-09)

Control set: 25 agent apps in `~/.cache/agentcanary-corpus-holdout4`, never used for tuning.
Measured once (battery output `bat-h4.json`, 3-line tolerance); this note reviews that single run.
Every finding was read in the code. Verdicts are in `tests/eval/holdout4_real_projects.json`
(`expected` = true, `known_false_positives` = false, `debatable`). Blind labels are in
`tests/eval/blind-agent-holdout4/`; 21 labels inside MCP server code now carry `"scope": "out"`
(same criterion as `blind-agent-analysis-2026-12-09.md`).

## Headline

| metric | holdout4 | 65-app battery |
|---|---|---|
| findings | 78 (13 of 25 projects) | - |
| precision, true / (true + false) | 22/61 (36 %) | 18/23 reviewed (78 %) |
| precision, debatable counted as false | 22/78 (28 %) | - |
| blind recall, high+medium, in scope | 1/10 (10 %) | 14/100 (14 %) |
| blind recall, high+medium, before scope | 1/20 | - |
| blind recall, all confidences, in scope | 3/49 | - |

Reading: recall is in line with the battery (both low, about 1 in 10). Precision is much worse
than on the battery: the tuned rules generalise poorly, and most false positives come from
three preview rules (AGL706, AGL305, AGL206) that had little or no real-project exposure.

## Precision per rule

| rule | true | false | debatable | note |
|---|---|---|---|---|
| AGL418 | 8 | 0 | 13 | all 21 are file writes or fixed commands; debatable = writes of the agent's own state at fixed paths, fixed read-only commands (Decepticon) |
| AGL506 | 8 | 0 | 1 | redamon's 7 built-in provider branches lack both caps; the debatable one is a benchmark script |
| AGL401 | 2 | 0 | 0 | nexent delete file/directory; same lines also reported by AGL418 (double report) |
| AGL305 | 2 | 11 | 0 | true only in OpenExecutive grounding (`except: log "allowing"; return None`); 11 false are `try` blocks whose `except` refuses, skips or touches no control |
| AGL501 | 1 | 0 | 0 | pydantic-deep library default `UsageLimits(request_limit=None)` |
| AGL703 | 1 | 0 | 0 | `uvx mcp-server-linkedin@latest` |
| AGL706 | 0 | 16 | 0 | all in Decepticon exploit SKILL.md files: payloads that read the *target's* `/.env` in an authorised pentest |
| AGL206 | 0 | 4 | 0 | outbound `Authorization` built from an env service token (AiSOC) or a user-submitted token under test (mcp-memory-service), never the inbound header |
| AGL201 | 0 | 3 | 0 | fake `sk-` keys in nexent e2e tests |
| AGL421 | 0 | 0 | 3 | real `trust_remote_code` with no revision, but in a benchmark script |
| AGL604 | 0 | 2 | 0 | `BLOCK_NONE` in an option list and an enum mapping; the shipped default is `BLOCK_MEDIUM_AND_ABOVE` |
| AGL304 | 0 | 1 | 0 | `_ensure_watchlist_table()` is not a check |
| AGL308 | 0 | 1 | 0 | `getattr` on a stats counter named from ingested BloodHound JSON, not model output |
| AGL606 | 0 | 1 | 0 | client-side `AgentCard` built to call a remote agent, not served |
| total | 22 | 39 | 17 | |

Concentration: 16 of 39 false are AGL706 in a single project; without it precision is 22/45 (49 %).
AGL305 (11 F) and AGL206 (4 F) account for most of the rest.

Patterns behind the false positives (one line each, for later rule work; not done here):

- AGL305 fires on any `try` around a call that looks like a check; it does not test whether the
  `except` branch returns the allow value. Here `except` returned `None`/`[]`/refusal or retried.
- AGL206 treats any `Authorization: Bearer {x}` on an outbound call in a route module as forwarded;
  it does not prove `x` comes from the inbound request headers.
- AGL706 does not distinguish exfiltration of the developer's host from documented payloads aimed
  at a placeholder target (`<TARGET>`, `<CALLBACK>`).
- AGL201 reports test fixtures under `test-e2e/` (path not recognised as tests).
- AGL604 reports `BLOCK_NONE` as a list or dict value, not as a value assigned to a threshold.

## Recall against the blind labels

70 blind labels; 21 marked out of scope (MCP server code: google_workspace_mcp 6, linkedin-mcp-server 4,
mcp-atlassian 4, CodeGraphContext 2, switch 2, davinci-resolve-mcp 1, QuantDinger 1). In scope: 49,
of which 10 high or medium. Hits: pydantic-deepagents `agent.py:233` (medium, via AGL418 at :232),
nexent `create_file_tool.py:103` and `delete_file_tool.py:90` (low).

Kept in scope although the project is an MCP server: mcp-memory-service `harvest/*` (3 low; server
internals that call an LLM, not tool definitions or transport) and the linkedin-mcp-server
`.mcp.json` finding (client config).

### Missed high/medium labels (in scope) and cause

Cause codes as in `blind-agent-analysis-2026-12-09.md`: (1) label wrong, (2) matching artefact,
(3) shape not recognised (G generic, N project-specific), (4) no rule, (5) out of scope.

| # | project | blind location | kind/conf | cause | note |
|---|---|---|---|---|---|
| 1 | nexent | sdk/nexent/core/tools/terminal_tool.py:341 | tool-power/high | 4 | smolagents tool recognised (we hit its sibling tools); command runs over a paramiko SSH channel, not a recognised process sink |
| 2 | nexent | sdk/nexent/core/tools/send_email_tool.py:125 | tool-power/high | 4 | smtplib send from a custom tool; messaging is a sink only for built-in toolkits |
| 3 | nexent | sdk/nexent/core/tools/sql_tools/postgres_tool.py:172 | tool-power/med | 3 G | model SQL reaches `cursor.execute(sql)` through `super().forward` in a base class; AGL418 judges SQL from literal statements only |
| 4 | Decepticon | .../tools/bash/bash.py:452 | tool-power/med | 3 G | LangChain `@tool` whose command goes through `get_sandbox(config)` (docker/tmux helper in another module); same-file helpers only |
| 5 | Decepticon | .../agents/middleware_slots.py:483 | guardrail-fail-open/med | 3 N | project HITL middleware slot returns None unless `DECEPTICON_HITL__ENABLED` is set |
| 6 | pydantic-deepagents | pydantic_deep/agent.py:466 | tool-power/med | 3 N | library-internal default: execute approval False when `interrupt_on` is empty; readable only inside this library's own code |
| 7 | pydantic-deepagents | pydantic_deep/features/browser/toolset.py:521 | tool-power/med | 4 | `execute_js` runs model JS via Playwright `page.evaluate`; browser control is not a capability in the sink spec |
| 8 | AstrBot | .../main_agent/workspace.py:77 | untrusted-into-prompt/med | 4 | workspace `EXTRA_PROMPT.md`, writable by the agent's own tools, appended to the system prompt; no rule for file-borne instructions |
| 9 | fastapi-langgraph-agent-production-ready-template | app/core/prompts/__init__.py:25 | untrusted-into-prompt/med | 3 G | mem0 search results reach the system template through graph state and `**kwargs` in another module; AGL301/AGL307 need a direct flow |

By cause: 4 (no rule or sink) 4, 3 G 3, 3 N 2, 1 and 2 none. Before the scope decision the other 10
high/medium misses were all MCP server tools or transport (5m).

Notably the battery's top fixes would recover little here: only #3 (SQL through a base class) and
#4 (cross-module helper) are generic shape gaps; the rest need new sinks (SSH, SMTP, browser JS) or
new rules.

## Comparison with the 65-app battery

- Recall holds: 1/10 here vs 14/100 there. Neither set reaches meaningful coverage of what a
  reviewer flags; the gap is sinks and rules, not tuning.
- Precision does not hold: 36 % here vs 78 % on reviewed battery findings. On holdout4 the drop is
  driven by preview rules with no or few findings on the battery (AGL706 0/16, AGL305 2/13, AGL206 0/4, AGL201 0/3 on tests).
- AGL418 again produces many debatable findings (13 of 21): writes of the agent's own state at
  fixed paths. Same pattern as the battery's B21/B28 debatable cases.
- AGL506 stays mostly true on agent model setup (8/9) and again flags a benchmark script.
- Scope: 21 of 70 blind labels (10 of 20 high/medium) sit in MCP server code, the same order as the
  battery (38 of 127 misses).
