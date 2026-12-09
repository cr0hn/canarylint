import os

from anthropic import AnthropicBedrock

client = AnthropicBedrock()


def ask():
    key = os.environ["SERVICE_API_KEY"]
    return client.messages.create(
        model="claude-sonnet-4-5",
        max_tokens=256,
        messages=[{"role": "user", "content": "key: " + key}],
    )
