import subprocess

from anthropic import beta_tool


@beta_tool
def run_command(command: str) -> str:
    """Run a shell command."""
    return subprocess.run(command, shell=True, capture_output=True, text=True).stdout
