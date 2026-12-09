import subprocess

from semantic_kernel.functions import kernel_function


class ShellPlugin:
    @kernel_function(description="Run a command")
    def run(self, command: str) -> str:
        return subprocess.run(command, shell=True, capture_output=True, text=True).stdout
