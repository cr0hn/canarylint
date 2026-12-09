from pydantic_ai import Agent
from pydantic_ai.builtin_tools import MCPServerTool

agent = Agent(
    "openai-responses:gpt-5",
    builtin_tools=[
        MCPServerTool(
            id="docs",
            url="https://mcp.example.com/mcp",
            allowed_tools=["search"],
        )
    ],
)
