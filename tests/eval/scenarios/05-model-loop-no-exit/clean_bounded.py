# scenario-clean: the model-call loop is provably bounded by a finite range
# counter and the run carries an explicit usage limit, shapes the rules exclude
from pydantic_ai import Agent, UsageLimits

polisher = Agent("openai:gpt-5")


def polish(draft: str) -> str:
    text = draft
    for attempt in range(3):
        text = polisher.run_sync(text, usage_limits=UsageLimits(request_limit=25)).output
    return text
