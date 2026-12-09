from claude_agent_sdk import ClaudeAgentOptions, query


async def chat(prompt: str) -> None:
    options = ClaudeAgentOptions(max_turns=None, max_budget_usd=1.0)
    async for message in query(prompt=prompt, options=options):
        print(message)
