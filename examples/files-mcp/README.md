# files-mcp (FastMCP, Claude Agent SDK, Claude Code config)

An MCP file server for a workspace, an agent that tidies it with the Claude
Agent SDK, and the project's MCP and Claude Code configuration. Pinned:
`fastmcp==2.12.2`, `claude-agent-sdk==0.1.0`.

## Bad practices

- AGL405, AGL505 and AGL418 (`agent.py`): `permission_mode="bypassPermissions"`
  with `Bash` allowed, no hook and no `max_turns` or budget.
- AGL703 (`.mcp.json`): `npx -y @modelcontextprotocol/server-filesystem` with no
  version runs whatever is published at start.
- AGL701 (`.claude/settings.json`): `defaultMode` is `bypassPermissions`.

`fixed/` adds a token verifier and path confinement to the server, a
`PreToolUse` hook plus `max_turns` and `max_budget_usd` to the agent, pins the
MCP package and uses the `default` permission mode.

```
$ agentcanary check examples/files-mcp
examples/files-mcp/.mcp.json:3:49: AGL703 [medium/high, stable] MCP server launched from an unpinned package
examples/files-mcp/agent.py:6:15: AGL418 [medium/medium, stable] Tool with a powerful capability and no human approval
examples/files-mcp/agent.py:10:26: AGL505 [medium/medium, stable] Agent run with no limit where the runtime has none by default
scanned 4 files (0 with errors), 3 findings

$ agentcanary check examples/files-mcp/fixed
scanned 2 files (0 with errors), 0 findings
```

With `--preview` the scan adds AGL701 (`.claude/settings.json:2:35`) and AGL405 (`agent.py:7:25`); the fixed version stays clean.
