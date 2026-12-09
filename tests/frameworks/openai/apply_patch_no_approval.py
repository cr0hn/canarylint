from agents import Agent, ApplyPatchTool

editor = make_editor()
agent = Agent(name="coder", tools=[ApplyPatchTool(editor=editor)])
