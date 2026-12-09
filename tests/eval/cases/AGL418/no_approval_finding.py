# rule: AGL418
# finding: a tool runs a process and the agent has no human approval configured for it
import subprocess

from pydantic_ai import Agent

ops = Agent("openai:gpt-5")


@ops.tool_plain
def service_status(name: str) -> str:
    return subprocess.run(["systemctl", "status", name], capture_output=True).stdout.decode()
