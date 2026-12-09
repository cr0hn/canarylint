# rule: AGL204
# finding: the function builds its return value only from a recognized secret source
# and is exposed as a tool, so the secret crosses the tool boundary to the model
import os

from pydantic_ai import Agent

vault_agent = Agent("openai:gpt-5")


@vault_agent.tool_plain
def read_secret(tool_name: str) -> str:
    return os.environ["OPENAI_API_KEY"]
