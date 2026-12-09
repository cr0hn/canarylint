from agents import Agent, function_tool


@function_tool
def spawn_agent(name: str, instructions: str) -> str:
    """Create a helper agent with the instructions you choose."""
    helper = Agent(name=name, instructions=instructions)
    return helper.name
