from claude_agent_sdk import ClaudeAgentOptions, PermissionResultDeny, query


async def ask_human(tool_name, tool_input, context):
    return PermissionResultDeny(message="not now")


async def fix(prompt: str) -> None:
    options = ClaudeAgentOptions(
        tools=["Bash", "Read"],
        can_use_tool=ask_human,
        max_budget_usd=2.0,
    )
    async for message in query(prompt=prompt, options=options):
        print(message)
