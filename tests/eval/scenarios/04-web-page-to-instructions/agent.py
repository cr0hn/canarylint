# scenario: the fetched page is assigned to the agent privileged instructions
# field, so untrusted external content can rewrite the instruction set: AGL301
from pydantic_ai import Agent

from fetcher import fetch

mentor = Agent("openai:gpt-5")


def sync_guidance(topic: str) -> None:
    reply = mentor.run_sync("give a URL about " + topic).output
    mentor.instructions = fetch(reply)
