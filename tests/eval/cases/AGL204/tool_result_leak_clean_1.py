# rule: AGL204
# clean: the tool result exposes only public account data and no recognized secret
# source participates in the return value
from pydantic_ai import Agent

status_agent = Agent("openai:gpt-5")


@status_agent.tool_plain
def status(account_email: str) -> str:
    return f"account {account_email} is active"
