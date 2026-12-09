from anthropic import Anthropic, beta_tool

client = Anthropic()


@beta_tool
def weather(city: str) -> str:
    """Weather for a city."""
    return "sunny"


def go(question: str) -> None:
    runner = client.beta.messages.tool_runner(
        model="claude-sonnet-4",
        max_tokens=512,
        messages=[{"role": "user", "content": question}],
        tools=[weather],
    )
    for message in runner:
        print(message)
