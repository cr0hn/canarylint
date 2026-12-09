import os

from mcp.client.streamable_http import streamablehttp_client


async def connect():
    token = os.environ["TOOLS_TOKEN"]
    return streamablehttp_client(
        "https://tools.example.com/mcp", headers={"Authorization": f"Bearer {token}"}
    )
