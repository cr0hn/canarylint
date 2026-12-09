# Competitors against the blind agent-practice labels (2026-12-09)

Question: do existing tools find the agent-practice problems that a blind reviewer labelled in the 65 projects (`tests/eval/{real,holdout,probe}_real_projects.json`)? Labels: `tests/eval/blind-agent/<project>.json`, 100 high+medium and 170 low in-scope labels (`"scope": "out"` skipped). Scoring: `tools/score_competitors.py`, same matching as `scripts/eval_battery.py` (same normalized relative path, line difference <= 3).

## Tools and versions

| Tool | Version | Notes |
|---|---|---|
| autonomyproof | scanner 0.23.0 | Agent security scanner; findings with file and line. |
| bandit | 1.9.4 | Python SAST, all default tests. |
| semgrep (ai-best-practices) | 1.179.0 | Rule pack `rules.ai.ai-best-practices.*` (hooks, prompt files, shell scripts). |
| semgrep-python | 1.179.0 | Rule pack `rules.python.*` (general Python). |
| agentic-radar | version not recorded | Emits a workflow graph (nodes, edges, tools) with no file or line; ran OK on 14 of 67 projects (exit 1 on the rest, framework not detected). |
| mcp-scan | not run | Skipped on purpose: it uploads to Snyk and launches the MCP servers. |

Commands: the run folder holds only raw JSON and `runs.tsv` (tool, project, exit code, seconds, findings); the exact command lines were not saved. From the outputs: bandit with `-r -f json`, semgrep with `--json` and one rule dir each, autonomyproof and agentic-radar in their JSON modes. Exit code 1 is normal for tools that report findings. Raw data: `~/.cache/agentcanary-bench/competitors-2026-12-09/<tool>/<project>.json` (agentic-radar files are `<project>.<framework>.json`).

## Results

Reproduce: `python3 tools/score_competitors.py --ours <battery json>` (agentcanary row from the already scored battery run `bat-agent2`).

| Tool | Recall high+med | Recall low | Findings | Per project | On-target (within 3 lines of any label) | Runtime (sum, s) |
|---|---|---|---|---|---|---|
| agentcanary | 14/100 | 4/170 | 95 | 1.5 | 16/95 (16.8%) | n/a (not in runs.tsv) |
| autonomyproof | 7/100 | 5/170 | 8644 | 133.0 | 14 (0.2%) | 2658 |
| bandit | 7/100 | 6/170 | 252462 | 3884.0 | 14 (0.0%) | 722 |
| semgrep (ai-best-practices) | 0/100 | 3/170 | 570 | 8.8 | 12 (2.1%) | 3519 |
| semgrep-python | 6/100 | 4/170 | 7181 | 110.5 | 13 (0.2%) | 5190 |
| agentic-radar | 0/100 | 0/170 | 0 locatable | 0 | 0 | 2934 |

Notes on the numbers: the agentcanary hit flag also counts evidence-trace matches (battery semantics), so its recall is slightly favoured against competitors that only have a primary location. Runtime includes cold starts and the bench machine load; it is indicative, not a benchmark. Bandit's 252k findings are mostly test-file asserts and `subprocess` imports.

## Recall by blind kind (high+medium)

| Kind | agentcanary | autonomyproof | bandit | semgrep | semgrep-python | agentic-radar |
|---|---|---|---|---|---|---|
| delegation | 0/1 | 0/1 | 0/1 | 0/1 | 0/1 | 0/1 |
| excessive-tools | 0/8 | 0/8 | 0/8 | 0/8 | 1/8 | 0/8 |
| exposed-agent | 1/11 | 0/11 | 3/11 | 0/11 | 0/11 | 0/11 |
| guardrail-fail-open | 2/7 | 0/7 | 0/7 | 0/7 | 0/7 | 0/7 |
| memory-poisoning | 0/7 | 0/7 | 0/7 | 0/7 | 0/7 | 0/7 |
| model-output-trusted | 0/1 | 0/1 | 1/1 | 0/1 | 1/1 | 0/1 |
| no-limits | 1/3 | 0/3 | 0/3 | 0/3 | 0/3 | 0/3 |
| other | 0/2 | 0/2 | 0/2 | 0/2 | 0/2 | 0/2 |
| remote-trust | 2/5 | 1/5 | 0/5 | 0/5 | 0/5 | 0/5 |
| secret-exposure | 0/2 | 0/2 | 0/2 | 0/2 | 0/2 | 0/2 |
| tool-power-no-approval | 8/44 | 6/44 | 3/44 | 0/44 | 4/44 | 0/44 |
| untrusted-into-prompt | 0/9 | 0/9 | 0/9 | 0/9 | 0/9 | 0/9 |

## Spot-check of 5 matched competitor findings

| Tool, project, location | What the tool reported | Blind label | Verdict |
|---|---|---|---|
| autonomyproof, crewai-studio, `app/tools/CustomApiTool.py:37` | AG022 disabled TLS verification and AG018 no timeout on `requests.request(...)` | Model picks HTTP method, endpoint and headers | Coincidental: same call, different problem |
| autonomyproof, langchain-chatchat, `.../tools_factory/shell.py:15` | AG025 shell interpreter tool exposed to the agent | `shell` tool runs the model string through `ShellTool` | Real |
| bandit, mysql-mcp-server, `server.py:598` | B104 binding to all interfaces (`host = os.getenv("MCP_SSE_HOST", "0.0.0.0")`) | SSE transport bound to 0.0.0.0 by default | Real |
| bandit, multi-agent-cad, `_node_execution.py:175` | B603 `subprocess.run([sys.executable, script])` | LLM-generated script run with subprocess | Real location, generic reason (B603 fires on any subprocess call) |
| semgrep-python, nanobot, `nanobot/config/schema.py:443` | `return-not-in-function` on a pydantic field line | `enabled_tools` default `["*"]` | Coincidental: parser artifact on that line |

Two of five are real, one is real by luck of the generic rule, two are coincidences. Extrapolating, roughly half of the 7 and 6 competitor hits are not "the tool understood the problem".

## Conclusions

- Bandit and Semgrep are SAST for classic vulnerabilities, not built for agent practices (missing approval, guardrails failing open, untrusted data into prompts, memory poisoning, no limits). Their few hits are shell, subprocess and bind-all patterns that happen to overlap the labels.
- Recall overlap is line proximity, not understanding: with 3-line tolerance a tool that emits 252k findings hits 7 labels by chance density; on-target is below 3% for every competitor against 16.8% for agentcanary.
- autonomyproof is the only competitor aimed at this domain and reaches half of agentcanary's recall (7/100 against 14/100) at 90 times the finding volume. Most kinds (prompt injection paths, memory, secrets, guardrails) get 0 from every competitor.
- agentic-radar produces a workflow graph with no locations, so it cannot be scored by file and line; its 0 means "not comparable", not "found nothing".
- Absolute recall is low for everyone (agentcanary included, 14%): the blind labels are broad judgement calls, so this shows relative position, not coverage. mcp-scan was not run (uploads to Snyk, launches servers), so the MCP-specific competitor is missing.

## Sealed control (holdout4)

Same tools and rule packs, run once on the 25 sealed projects of `tests/eval/holdout4_real_projects.json` (corpus `~/.cache/agentcanary-corpus-holdout4`), scored against `tests/eval/blind-agent-holdout4/` (`"scope": "out"` skipped). Raw output and `runs.tsv` (this time WITH the exact command line per run, last column): `~/.cache/agentcanary-bench/competitors-holdout4-2026-12-09/<tool>/<project>.json`. agentic-radar and mcp-scan were not run (no file or line output; uploads to Snyk). Up to 3 processes in parallel, so the seconds column is the sum of per-run wall times under that load (indicative only).

Reproduce: `python3 tools/score_competitors.py --bench ~/.cache/agentcanary-bench/competitors-holdout4-2026-12-09 --blind-dir blind-agent-holdout4 --sets holdout4_real_projects.json --ours <battery json>` (agentcanary row from the battery run `bat-h4`; its labels are filtered to those still in scope).

| tool | recall high+med | recall low | findings | per project | on-target | seconds |
|---|---|---|---|---|---|---|
| agentcanary | 1/10 | 2/37 | 78 | 3.1 | 4/78 (5.1%) | n/a |
| autonomyproof | 2/10 | 4/37 | 12125 | 485.0 | 7/12125 (0.1%) | 927 |
| bandit | 0/10 | 2/37 | 351433 | 14057.3 | 2/351433 (0.0%) | 328 |
| semgrep | 0/10 | 0/37 | 328 | 13.1 | 0/328 (0.0%) | 3079 |
| semgrep-python | 1/10 | 1/37 | 9656 | 386.2 | 3/9656 (0.0%) | 10014 |

| kind (high+med) | agentcanary | autonomyproof | bandit | semgrep | semgrep-python |
|---|---|---|---|---|---|
| guardrail-fail-open | 0/1 | 0/1 | 0/1 | 0/1 | 0/1 |
| memory-poisoning | 1/1 | 0/1 | 0/1 | 0/1 | 0/1 |
| tool-power-no-approval | 0/6 | 1/6 | 0/6 | 0/6 | 1/6 |
| untrusted-into-prompt | 0/2 | 1/2 | 0/2 | 0/2 | 0/2 |
