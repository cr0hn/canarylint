from crewai import Agent
from crewai_tools import CodeInterpreterTool

interpreter = CodeInterpreterTool()
coder = Agent(role="coder", goal="write code", backstory="b", tools=[interpreter])
