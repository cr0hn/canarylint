import subprocess

from pydantic_ai import Agent


def run_shell(command: str) -> str:
    return subprocess.run(command, shell=True, capture_output=True, text=True).stdout


agent = Agent("openai:gpt-5", tools=[run_shell])
