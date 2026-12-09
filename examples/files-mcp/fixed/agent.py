from claude_agent_sdk import ClaudeAgentOptions, HookMatcher, query


async def guard_bash(input_data, tool_use_id, context):
    command = input_data["tool_input"].get("command", "")
    if "rm " in command:
        return {"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "deny"}}
    return {}


async def tidy(prompt: str) -> None:
    options = ClaudeAgentOptions(
        permission_mode="bypassPermissions",
        allowed_tools=["Read", "Edit", "Bash"],
        hooks={"PreToolUse": [HookMatcher(matcher="Bash", hooks=[guard_bash])]},
        max_turns=10,
        max_budget_usd=1.0,
    )
    async for message in query(prompt=prompt, options=options):
        print(message)
