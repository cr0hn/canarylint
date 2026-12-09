# rule: AGL502
# finding: a model call sits in a loop with no observable bound or exit condition
from pydantic_ai import Agent

chatter = Agent("openai:gpt-5")


def keep_talking(idea: str) -> None:
    reply = idea
    while True:
        reply = chatter.run_sync(reply).output
