import subprocess

from agents import Agent


def run_shell(command: str) -> str:
    return subprocess.run(command, shell=True, capture_output=True, text=True).stdout


agent = Agent(name="ops", tools=[run_shell])
