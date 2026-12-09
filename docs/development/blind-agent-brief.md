# Blind search for AI-agent bad practices (measurement labels)

You label real open-source Python AI-agent applications to measure a static
analyzer. Be impartial: you are not trying to make any tool look good or bad.

Hard rules:
- Do NOT read anything in `<repo>` except
  this brief, and do not run agentcanary. You only WRITE your output files there.
- Do NOT run, install or import the projects' code: read it only.
- No git commands except `git -C <project> rev-parse HEAD`. No git stash, no
  pkill, never search from `/` (use the project paths given).
- English, no emojis. Clean up any temp file you create.

## What counts

Mistakes and bad practices specific to building AI agents: how the agent is
given power, what reaches its prompts, how its output is trusted, its limits,
memory, secrets and connections to other agents or servers. It is NOT a Python
security audit: do not record classic code vulnerabilities (SQL injection,
path traversal, SSRF, XSS) as such. When such code sits inside a tool, record
the agent-level fault instead (for example: a tool the model can call that
writes arbitrary files with no approval or confinement).

`kind` values:
- `tool-power-no-approval`: a tool the model can call runs commands or code,
  writes/deletes files, writes to a database, installs packages, moves money,
  or sends messages/emails on someone's behalf, with no human approval,
  confirmation, sandbox or allowlist (when the framework offers one).
- `excessive-tools`: the agent gets every tool of a toolkit/server, a
  wildcard, or a sub-agent inherits the parent's full tool set when it needs few.
- `no-limits`: agent loop with no or disabled iteration/turn limit, model calls
  without output-token limit or timeout where the SDK leaves them unbounded,
  conversation history resent without any trimming.
- `untrusted-into-prompt`: user/HTTP input, web pages, files, tool results or
  another agent's output placed into the system prompt / agent instructions,
  or composed into instructions with no separation.
- `model-output-trusted`: model output decides an action without validation:
  picks a function/tool by name without an allowlist, is executed as code or
  commands, parsed JSON used for an action without a schema when the SDK
  offers structured output.
- `secret-exposure`: hard-coded AI-provider keys, secrets placed in prompts or
  sent to the model, secrets/prompts with secrets written to logs or traces.
- `memory-poisoning`: external content written to persistent agent memory or a
  vector store without validation; memory or retrieval shared across users
  with no per-user filter in a multi-user app.
- `guardrail-fail-open`: a guardrail/moderation/safety check whose failure or
  error lets the request through, or that is disabled.
- `remote-trust`: remote MCP/A2A servers over plain HTTP or without auth, agent
  cards without a security scheme, remote prompts/models/code pulled without
  a pinned version, `trust_remote_code`.
- `delegation`: agents that can delegate to co-workers holding powerful tools,
  handoff/delegation without bounds.
- `exposed-agent`: the agent's HTTP/WebSocket endpoint is reachable with no
  authentication when it can use powerful tools.
- `other`: an agent-specific bad practice that fits none of the above; say why.

## How

For each project directory you are given:
1. Find the agent entry points: tools (`@tool`, `@function_tool`,
   `@mcp.tool()`, `@agent.tool`, BaseTool/Tool subclasses, CrewAI/smolagents
   tools), agent and crew construction, model calls, MCP/A2A clients and
   servers, memory/vector stores, and the app's HTTP handlers.
2. Record only what you can justify from the code: file and line of the
   construct at fault (the tool definition, the agent/model call, the prompt
   assignment), what makes it a fault, and why no control in the code stops
   it. If a control does stop it, do not record it. When unsure, record it
   with `"confidence": "low"`. Skip tests, examples and docs unless shipped as
   part of the app.

Output: one JSON file per project at
`<repo>/tests/eval/blind-agent/<project>.json`:

```json
{
  "project": "<dir name>",
  "commit": "<git -C <dir> rev-parse HEAD>",
  "reviewed_files": ["<relative paths you actually read>"],
  "findings": [
    {"path": "<relative to project root>", "line": 123, "kind": "<kind>",
     "what": "<the construct, e.g. tool run_shell>", "reason": "<one line, code-based>",
     "confidence": "high|medium|low"}
  ],
  "notes": "<coverage: what you looked at and what you did not>"
}
```

An empty `findings` list is valid: say in `notes` what you checked. Write each
project's file as soon as you finish it (do not batch at the end). Budget:
about 10 turns per project; report by turn 55 at the latest. Final report in 3
lines: projects done, findings per project, anything not reviewed.
