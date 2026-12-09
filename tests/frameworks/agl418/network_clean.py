import requests
from pydantic_ai import Agent

agent = Agent("openai:gpt-5")


@agent.tool_plain
def search(query: str) -> str:
    return requests.get("https://search.example.com", params={"q": query}).text
