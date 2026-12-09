from agents import Agent
from agents.mcp import MCPServerStdio, create_static_tool_filter

github = MCPServerStdio(
    params={"command": "github-mcp-server", "args": ["stdio"]},
    tool_filter=create_static_tool_filter(allowed_tool_names=["list_issues", "add_labels"]),
)
agent = Agent(name="triager", instructions="Label new issues.", mcp_servers=[github])
