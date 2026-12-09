from anthropic import Anthropic

client = Anthropic()


def go(question: str, tools: list) -> None:
    runner = client.beta.messages.tool_runner(
        model="claude-sonnet-4",
        max_tokens=512,
        messages=[{"role": "user", "content": question}],
        tools=tools,
        max_iterations=None,
    )
    runner.until_done()
