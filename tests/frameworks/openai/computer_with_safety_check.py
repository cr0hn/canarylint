from agents import Agent, ComputerTool


def confirm(data):
    return ask_human(data)


agent = Agent(
    name="browser",
    tools=[ComputerTool(computer=make_computer(), on_safety_check=confirm)],
)
