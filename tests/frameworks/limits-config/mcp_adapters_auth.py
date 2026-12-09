import os

from langchain_mcp_adapters.client import MultiServerMCPClient

client = MultiServerMCPClient(
    {
        "tools": {
            "url": "https://tools.example.com/mcp",
            "transport": "streamable_http",
            "headers": {"Authorization": "Bearer " + os.environ["TOOLS_TOKEN"]},
        }
    }
)
