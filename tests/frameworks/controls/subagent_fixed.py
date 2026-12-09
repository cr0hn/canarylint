from agents import Agent, function_tool


@function_tool
def research(topic: str) -> str:
    """Research one topic with a fixed helper agent."""
    helper = Agent(name="researcher", instructions="Research the topic and summarise it.")
    return helper.name + topic
