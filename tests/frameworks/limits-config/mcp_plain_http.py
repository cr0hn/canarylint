from mcp.client.streamable_http import streamablehttp_client


async def connect():
    return streamablehttp_client("http://tools.example.com/mcp")
