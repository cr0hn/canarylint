from pydantic_ai import Agent

from tools import run_shell

agent = Agent("openai:gpt-5", tools=[run_shell])
