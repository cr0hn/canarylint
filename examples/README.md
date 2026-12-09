# Examples

Five small agent apps, one per framework, each with realistic agent bad
practices (tool control, limits, sensitive data to the model, configuration)
that agentcanary reports with its default rules, and a `fixed/` variant it
reports clean. Each app README lists what `--preview` adds. The apps are never
meant to be installed or run; they are only read by the analyzer.

| App | Framework | Bad practices | Default rules | Preview adds |
| --- | --- | --- | --- | --- |
| [support-bot](support-bot/) | OpenAI Agents SDK | provider key in instructions, model-defined sub-agents, run limit disabled | AGL202, AGL301, AGL501 | AGL417 |
| [devops-assistant](devops-assistant/) | LangGraph | hardcoded key, system commands without approval, shared chat memory | AGL201, AGL418 | AGL205, AGL506 |
| [research-crew](research-crew/) | CrewAI | file writes without approval, unsafe code interpreter, unconfined file writer, SQL tool that can write | AGL418 | AGL406, AGL408, AGL409 |
| [data-analyst](data-analyst/) | Pydantic AI | secret in a tool result, destructive tool, web page as instructions, request limit disabled, approval that reaches nobody | AGL204, AGL301, AGL418, AGL501 | AGL413 |
| [files-mcp](files-mcp/) | FastMCP, Claude Agent SDK, Claude Code config | unpinned MCP package, shell tool without approval, no run limit, bypassed permissions | AGL418, AGL505, AGL703 | AGL405, AGL701 |

## Reproduce

Build once from the repository root, then scan each app directory (each scan
also reads its `fixed/` subdirectory, which is clean on the default rules).

```
cargo build --release -p agentcanary-cli
./target/release/agentcanary check examples/support-bot
./target/release/agentcanary check examples/support-bot/fixed
```

Output with the default rules (finding headline lines; the full report also
prints the evidence and remediation of each finding):

```
$ agentcanary check examples/support-bot
examples/support-bot/app.py:19:14: AGL301 [high/high, stable] External content promoted to privileged instructions
examples/support-bot/app.py:23:17: AGL202 [critical/high, stable] Sensitive data in model requests
examples/support-bot/app.py:32:14: AGL501 [medium/high, stable] Agent execution limit explicitly disabled

$ agentcanary check examples/devops-assistant
examples/devops-assistant/assistant.py:8:34: AGL201 [high/high, stable] Hardcoded provider credential
examples/devops-assistant/assistant.py:14:2: AGL418 [medium/medium, stable] Tool with a powerful capability and no human approval
examples/devops-assistant/assistant.py:21:2: AGL418 [medium/medium, stable] Tool with a powerful capability and no human approval

$ agentcanary check examples/research-crew
examples/research-crew/crew.py:15:2: AGL418 [medium/medium, stable] Tool with a powerful capability and no human approval

$ agentcanary check examples/data-analyst
examples/data-analyst/analyst.py:29:12: AGL204 [high/high, stable] Sensitive data exposed in tool results
examples/data-analyst/analyst.py:32:2: AGL418 [medium/medium, stable] Tool with a powerful capability and no human approval
examples/data-analyst/analyst.py:46:5: AGL301 [high/high, stable] External content promoted to privileged instructions
examples/data-analyst/analyst.py:50:52: AGL501 [medium/high, stable] Agent execution limit explicitly disabled

$ agentcanary check examples/files-mcp
examples/files-mcp/.mcp.json:3:49: AGL703 [medium/high, stable] MCP server launched from an unpinned package
examples/files-mcp/agent.py:6:15: AGL418 [medium/medium, stable] Tool with a powerful capability and no human approval
examples/files-mcp/agent.py:10:26: AGL505 [medium/medium, stable] Agent run with no limit where the runtime has none by default
```

Every `fixed/` directory reports `0 findings` on the default rules
(`scanned 1 files` for four apps, `scanned 2 files` for files-mcp). With
`--preview`, only devops-assistant/fixed reports something: AGL506, a preview
rule its fix does not address.


## Why a plain `agentcanary check .` stays clean

The repository `pyproject.toml` disables every rule under `examples/` through
`[tool.agentcanary.per-file-ignores]`. This applies when the scan root is the
repository, so scanning one example file by path from the repository root
(`check examples/support-bot/app.py`) reports nothing; scan the app directory
as shown above.
