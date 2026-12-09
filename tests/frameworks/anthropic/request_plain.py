import os

from anthropic import AnthropicVertex

client = AnthropicVertex()


def ask():
    region = os.environ.get("DEPLOY_REGION", "eu")
    return client.messages.create(
        model="claude-sonnet-4-5",
        max_tokens=256,
        messages=[{"role": "user", "content": "region " + region}],
    )
