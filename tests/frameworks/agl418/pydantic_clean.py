from pathlib import Path

from pydantic_ai import Agent, DeferredToolRequests

agent = Agent("openai:gpt-5", output_type=[str, DeferredToolRequests])


@agent.tool_plain(requires_approval=True)
def save_report(path: str, text: str) -> str:
    Path(path).write_text(text)
    return "saved"
