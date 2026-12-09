import subprocess
import sys

from crewai.tools import BaseTool


class PythonRunner(BaseTool):
    name: str = "python"
    description: str = "Runs Python code."

    def _run(self, code: str) -> str:
        return subprocess.run([sys.executable, "-c", code], capture_output=True, text=True).stdout


class FixedScript(BaseTool):
    name: str = "version"
    description: str = "Prints the interpreter version."

    def _run(self, flag: str) -> str:
        return subprocess.run([sys.executable, "-c", "import sys; print(sys.version)"], capture_output=True, text=True).stdout
