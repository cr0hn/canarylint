import os

from agents import Agent, function_tool


def wipe(path: str) -> None:
    os.remove(path)


agent = Agent(name="ops", tools=[function_tool(wipe)])
