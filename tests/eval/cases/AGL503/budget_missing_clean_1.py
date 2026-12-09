# rule: AGL503
# clean: the agent run declares its budget through the framework's supported limit
# option, satisfying the configured project requirement
from pydantic_ai import Agent, UsageLimits

REQUIRED_BUDGET_TOKENS = 20000

summarizer = Agent("openai:gpt-5")


def run() -> None:
    summarizer.run_sync("summarize the transcript",
                        usage_limits=UsageLimits(total_tokens_limit=REQUIRED_BUDGET_TOKENS))
