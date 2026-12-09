from agents import Agent, ComputerTool

agent = Agent(name="browser", tools=[ComputerTool(computer=make_computer())])
