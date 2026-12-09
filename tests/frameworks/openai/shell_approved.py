import subprocess

from agents import Agent, ShellTool


def run_command(request):
    return subprocess.run(request.command, shell=True, capture_output=True).stdout


agent = Agent(name="ops", tools=[ShellTool(executor=run_command, needs_approval=True)])
