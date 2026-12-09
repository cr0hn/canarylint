from pathlib import Path

from pydantic_ai import Agent

agent = Agent("openai:gpt-5")


@agent.tool_plain
def save_report(path: str, text: str) -> str:
    Path(path).write_text(text)
    return "saved"
