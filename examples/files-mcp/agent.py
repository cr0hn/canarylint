from claude_agent_sdk import ClaudeAgentOptions, query


async def tidy(prompt: str) -> None:
    # Every tool call is approved without asking, and the run has no turn or budget limit.
    options = ClaudeAgentOptions(
        permission_mode="bypassPermissions",
        allowed_tools=["Read", "Edit", "Bash"],
    )
    async for message in query(prompt=prompt, options=options):
        print(message)
