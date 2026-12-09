import shlex
import subprocess

from anthropic import Anthropic

client = Anthropic()


def act(task: str) -> None:
    reply = client.messages.create(
        model="claude-sonnet-4",
        max_tokens=256,
        messages=[{"role": "user", "content": task}],
    )
    subprocess.run("echo " + shlex.quote(reply.content[0].text), shell=True)
