from pydantic_ai import Agent
from pydantic_ai.mcp import MCPServerStdio

planner = Agent("openai:gpt-4o")


def launch(topic: str):
    result = planner.run_sync(topic)
    return MCPServerStdio(result.output, args=["serve"])
