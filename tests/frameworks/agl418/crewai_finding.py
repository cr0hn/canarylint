import subprocess

from crewai.tools import BaseTool


class Deploy(BaseTool):
    name: str = "deploy"
    description: str = "Deploy the service."

    def _run(self, service: str) -> str:
        result = subprocess.run(["kubectl", "rollout", "restart", service], capture_output=True)
        return result.stdout.decode()
