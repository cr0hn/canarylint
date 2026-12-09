# scenario: the tool result is built only from a recognized secret source, so
# the secret crosses the tool boundary to the model: AGL204
from pydantic_ai import Agent

from keyring import load_token

ops = Agent("openai:gpt-5")


@ops.tool_plain
def current_token(kind: str) -> str:
    return load_token()
