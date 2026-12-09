from claude_agent_sdk import ClaudeAgentOptions, HookMatcher, query


async def block_rm(input_data, tool_use_id, context):
    return {}


async def fix(prompt: str) -> None:
    options = ClaudeAgentOptions(
        permission_mode="bypassPermissions",
        allowed_tools=["Bash"],
        hooks={"PreToolUse": [HookMatcher(matcher="Bash", hooks=[block_rm], on_failure="block")]},
        max_turns=10,
    )
    async for message in query(prompt=prompt, options=options):
        print(message)
