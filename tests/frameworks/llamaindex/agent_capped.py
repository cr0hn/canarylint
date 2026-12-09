import asyncio

from llama_index.core.agent.workflow import FunctionAgent
from llama_index.llms.openai import OpenAI


def add(a: int, b: int) -> int:
    """Add two numbers."""
    return a + b


agent = FunctionAgent(tools=[add], llm=OpenAI(model="gpt-4o"))
asyncio.run(agent.run("1+2", max_iterations=5))
