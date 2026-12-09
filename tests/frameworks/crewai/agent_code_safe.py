from crewai import Agent

coder = Agent(role="coder", goal="write code", backstory="b", allow_code_execution=True)
