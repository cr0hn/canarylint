import subprocess

from pydantic_ai import Agent
from pydantic_ai.toolsets import FunctionToolset

toolset = FunctionToolset()


@toolset.tool_plain
def run(command: str) -> str:
    return subprocess.run(command, shell=True, capture_output=True, text=True).stdout


agent = Agent("openai:gpt-4o", toolsets=[toolset])
