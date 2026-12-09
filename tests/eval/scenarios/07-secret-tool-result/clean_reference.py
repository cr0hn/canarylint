# scenario-clean: the tool result exposes only a masked reference, so no
# recognized secret source participates in the tool boundary
from pydantic_ai import Agent

notifier = Agent("openai:gpt-5")


@notifier.tool_plain
def token_reference(kind: str) -> str:
    return "token reference " + kind + " (redacted)"
