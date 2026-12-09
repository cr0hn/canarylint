import subprocess

from crewai.tools import BaseTool


class Base(BaseTool):
    name: str = "base"
    description: str = "base"


class Cleanup(Base):
    def _run(self, target: str) -> str:
        subprocess.run(["rm", "-rf", target])
        return "ok"
