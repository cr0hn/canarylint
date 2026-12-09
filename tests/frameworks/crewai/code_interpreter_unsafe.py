from crewai import Agent
from crewai_tools import CodeInterpreterTool

interpreter = CodeInterpreterTool(unsafe_mode=True)
coder = Agent(role="coder", goal="write code", backstory="b", tools=[interpreter])
