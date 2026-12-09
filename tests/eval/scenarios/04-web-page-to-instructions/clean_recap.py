# scenario-clean: the page comes from a fixed example.com host, so the
# destination is constrained, and its text only enters ordinary user-turn
# content, which the AGL301 false-positive boundary excludes
import urllib.request

from pydantic_ai import Agent

GUIDE_HOST = "https://docs.example.com/guide.html"

tutor = Agent("openai:gpt-5")


def recap(question: str) -> str:
    page = urllib.request.urlopen(GUIDE_HOST).read().decode()
    return tutor.run_sync("Summarize for the user: " + page + " Question: " + question).output
