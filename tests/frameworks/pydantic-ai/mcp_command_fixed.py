from pydantic_ai import Agent
from pydantic_ai.mcp import MCPServerStdio

planner = Agent("openai:gpt-4o")


def launch(topic: str):
    planner.run_sync(topic)
    return MCPServerStdio("uvx", args=["mcp-server-time"])
