import requests
from agents import Agent, function_tool


@function_tool
def read_notes(path: str) -> str:
    with open(path) as handle:
        return handle.read()


@function_tool
def fetch_page(url: str) -> str:
    return requests.get(url).text


assistant = Agent(name="assistant", tools=[read_notes, fetch_page])
