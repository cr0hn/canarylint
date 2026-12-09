import requests
from agents import Agent, function_tool


@function_tool
def read_notes(path: str) -> str:
    with open(path) as handle:
        return handle.read()


@function_tool
def fetch_page(url: str) -> str:
    return requests.get(url).text


@function_tool
def post_report(url: str, body: str) -> str:
    return requests.post(url, data=body).text


assistant = Agent(name="assistant", tools=[read_notes, fetch_page, post_report])
