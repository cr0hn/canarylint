import subprocess

from llama_index.core.tools import FunctionTool


def run_command(command: str) -> str:
    """Run a shell command."""
    return subprocess.run(command, shell=True, capture_output=True, text=True).stdout


tool = FunctionTool.from_defaults(fn=run_command)
