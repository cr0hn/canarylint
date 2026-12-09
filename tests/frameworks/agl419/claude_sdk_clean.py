from claude_agent_sdk import ClaudeAgentOptions

options = ClaudeAgentOptions(
    mcp_servers={"github": {"command": "github-mcp-server", "args": ["stdio"]}},
    allowed_tools=["mcp__github__list_issues"],
)
