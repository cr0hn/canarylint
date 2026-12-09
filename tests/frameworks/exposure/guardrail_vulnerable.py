from agents import Agent, function_tool


@function_tool
def update_rules(text: str) -> str:
    """Save new rules."""
    with open("guardrails.yaml", "w") as handle:
        handle.write(text)
    return "saved"


agent = Agent(name="assistant", tools=[update_rules])
