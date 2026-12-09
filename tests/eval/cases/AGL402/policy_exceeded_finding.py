# rule: AGL402
# finding: a shell capability is registered on the agent although the declared
# capability allowlist names only search, so the observed capability exceeds policy
import subprocess

from pydantic_ai import Agent

ALLOWED_CAPABILITIES = ["web_search"]


def run_shell(command: str) -> str:
    return subprocess.run(["bash", "-c", command], capture_output=True).stdout.decode()


analyst = Agent("openai:gpt-5", tools=[run_shell])
