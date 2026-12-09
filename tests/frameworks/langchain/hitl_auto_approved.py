import subprocess

from langchain.agents import create_agent
from langchain.agents.middleware import HumanInTheLoopMiddleware
from langchain_core.tools import tool


@tool
def run_cmd(cmd: str) -> str:
    """Run a command."""
    return subprocess.run(cmd, shell=True, capture_output=True, text=True).stdout


def build(model):
    review = HumanInTheLoopMiddleware(interrupt_on={"run_cmd": False})
    return create_agent(model, tools=[run_cmd], middleware=[review])
