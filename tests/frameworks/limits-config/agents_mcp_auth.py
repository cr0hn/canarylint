import os

from agents.mcp import MCPServerStreamableHttp

server = MCPServerStreamableHttp(
    params={
        "url": "https://tools.example.com/mcp",
        "headers": {"Authorization": "Bearer " + os.environ["TOOLS_TOKEN"]},
    }
)
