import subprocess

from crewai.tools import BaseTool


class RunShell(BaseTool):
    name: str = "run_shell"
    description: str = "Run a shell command"

    def _check(self) -> bool:
        try:
            return bool(self.name)
        except OSError:
            return False

    def _run(self, command: str) -> str:
        return subprocess.run(command, shell=True, capture_output=True, text=True).stdout
