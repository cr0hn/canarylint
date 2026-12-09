from claude_agent_sdk import ClaudeAgentOptions, query


async def fix(prompt: str) -> None:
    options = ClaudeAgentOptions(
        permission_mode="bypassPermissions",
        allowed_tools=["Read", "Bash"],
        max_turns=10,
    )
    async for message in query(prompt=prompt, options=options):
        print(message)
