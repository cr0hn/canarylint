# rule: AGL402
# clean: the only registered capability is the arithmetic helper named in the declared
# allowlist, so nothing conflicts with policy
from pydantic_ai import Agent

ALLOWED_CAPABILITIES = ["calculator"]


def add(a: int, b: int) -> int:
    return a + b


math_agent = Agent("openai:gpt-5", tools=[add])
