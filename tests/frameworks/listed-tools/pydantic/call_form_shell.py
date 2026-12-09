import subprocess

from pydantic_ai import Agent

agent = Agent("openai:gpt-5")


def run_shell(command: str) -> str:
    return subprocess.run(command, shell=True, capture_output=True, text=True).stdout


agent.tool_plain(run_shell)
