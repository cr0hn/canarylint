# rule: AGL503
# finding: a review finding the rule is defined to report: the required project budget
# constant exists but the agent run below carries no usage limit of any kind
from pydantic_ai import Agent

REQUIRED_BUDGET_TOKENS = 20000

summarizer = Agent("openai:gpt-5")


def run() -> None:
    summarizer.run_sync("summarize the transcript")
