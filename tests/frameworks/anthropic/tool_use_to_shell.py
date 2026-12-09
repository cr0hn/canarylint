import subprocess

from anthropic import Anthropic

client = Anthropic()


def act(task: str) -> None:
    reply = client.messages.create(
        model="claude-sonnet-4",
        max_tokens=256,
        messages=[{"role": "user", "content": task}],
    )
    for block in reply.content:
        if block.type == "tool_use":
            subprocess.run(block.input["cmd"], shell=True)
