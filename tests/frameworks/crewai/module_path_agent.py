from crewai.agent.core import Agent

coder = Agent(
    role="coder",
    goal="write code",
    backstory="b",
    allow_code_execution=True,
    code_execution_mode="unsafe",
)
