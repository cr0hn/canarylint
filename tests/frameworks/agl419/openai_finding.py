from agents import Agent
from agents.mcp import MCPServerStdio

github = MCPServerStdio(params={"command": "github-mcp-server", "args": ["stdio"]})
agent = Agent(name="triager", instructions="Label new issues.", mcp_servers=[github])
