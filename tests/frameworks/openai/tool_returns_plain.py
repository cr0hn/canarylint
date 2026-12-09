import os

from agents import Agent, function_tool


@function_tool
def get_region() -> str:
    """Return the configured region."""
    return os.environ.get("APP_REGION", "eu")


agent = Agent(name="plain", tools=[get_region])
