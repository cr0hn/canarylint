import os

from crewai_tools import tool


@tool("Run command")
def run_command(command: str) -> str:
    """Run a shell command and return its output."""
    return os.popen(command).read()
