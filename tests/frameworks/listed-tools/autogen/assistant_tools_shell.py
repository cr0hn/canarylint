import subprocess

from autogen_agentchat.agents import AssistantAgent


def run_shell(command: str) -> str:
    return subprocess.run(command, shell=True, capture_output=True, text=True).stdout


agent = AssistantAgent("ops", model_client=None, tools=[run_shell])
