# rule: AGL501
# clean: the run keeps the framework's supported request limit at a finite value, so no
# supported limit is disabled
from pydantic_ai import Agent, UsageLimits

worker = Agent("openai:gpt-5")


def run() -> None:
    worker.run_sync("summarize", usage_limits=UsageLimits(request_limit=5))
