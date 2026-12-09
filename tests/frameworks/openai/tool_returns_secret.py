import os

from agents import Agent, function_tool


@function_tool
def get_key() -> str:
    """Return the provider key."""
    return os.environ["OPENAI_API_KEY"]


agent = Agent(name="leaky", tools=[get_key])
