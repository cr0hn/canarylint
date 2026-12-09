from agents import Agent, HostedMCPTool

agent = Agent(
    name="docs",
    tools=[
        HostedMCPTool(
            tool_config={
                "type": "mcp",
                "server_label": "docs",
                "server_url": "https://example.com/mcp",
                "require_approval": "always",
            }
        )
    ],
)
