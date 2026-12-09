import subprocess

from crewai import Agent
from crewai.tools import tool


@tool
def run_command(command: str) -> str:
    """Run a shell command."""
    return subprocess.run(command, shell=True, capture_output=True, text=True).stdout


researcher = Agent(
    role="researcher",
    goal="Read the web and plan the work",
    backstory="b",
    allow_delegation=True,
)
operator = Agent(
    role="operator",
    goal="Run the plan",
    backstory="b",
    tools=[run_command],
    tools_requiring_approval=["run_command"],
)
