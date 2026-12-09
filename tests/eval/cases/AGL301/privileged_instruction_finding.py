# rule: AGL301
# finding: untrusted caller-supplied content is assigned to the privileged
# instructions field of an agent, not to ordinary message content
from pydantic_ai import Agent

builder = Agent("openai:gpt-5")


def adopt_policy(tool_output: str) -> None:
    builder.instructions = tool_output
