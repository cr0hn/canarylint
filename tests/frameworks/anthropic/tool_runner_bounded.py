from anthropic import AsyncAnthropic

client = AsyncAnthropic()


async def go(question: str, tools: list) -> None:
    runner = client.beta.messages.tool_runner(
        model="claude-sonnet-4",
        max_tokens=512,
        messages=[{"role": "user", "content": question}],
        tools=tools,
        max_iterations=5,
    )
    await runner.until_done()
