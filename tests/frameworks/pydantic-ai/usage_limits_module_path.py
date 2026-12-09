from pydantic_ai import Agent
from pydantic_ai.usage import UsageLimits

agent = Agent("openai:gpt-4o")


def main(question: str):
    return agent.run_sync(question, usage_limits=UsageLimits(request_limit=None)).output
