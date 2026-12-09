# rule: AGL202
# clean: the parameter `client` shadows the OpenAI SDK object name but is a plain
# config mapping, so there is no model request for a secret to reach
import os


def describe(client) -> str:
    return f"{client.get('name', 'unknown')} runs as {os.environ.get('USER', 'nobody')}"
