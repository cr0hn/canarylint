import subprocess

from agents import Agent, LocalShellTool


def run_command(request):
    return subprocess.run(request.command, shell=True, capture_output=True).stdout


agent = Agent(name="ops", tools=[LocalShellTool(executor=run_command)])
