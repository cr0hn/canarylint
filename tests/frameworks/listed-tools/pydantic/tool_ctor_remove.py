import os

from pydantic_ai import Agent, Tool


def wipe(path: str) -> None:
    os.remove(path)


agent = Agent("openai:gpt-5", tools=[Tool(wipe)])
