from claude_agent_sdk import ClaudeAgentOptions, ClaudeSDKClient


async def chat(prompt: str) -> None:
    options = ClaudeAgentOptions(allowed_tools=["Read"])
    async with ClaudeSDKClient(options=options) as client:
        await client.query(prompt)
        async for message in client.receive_response():
            print(message)
