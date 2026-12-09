from pydantic_ai import Agent
from pydantic_ai.mcp import MCPServerStdio

server = MCPServerStdio("uvx", args=["mcp-server-git"], env={"HOME": "/srv/agent"})
agent = Agent("openai:gpt-4o", toolsets=[server])
