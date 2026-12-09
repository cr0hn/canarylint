# rule: AGL418
# clean: the tool that runs a process is declared with the framework's human-approval flag
import subprocess

from pydantic_ai import Agent

ops = Agent("openai:gpt-5")


@ops.tool_plain(requires_approval=True)
def service_status(name: str) -> str:
    return subprocess.run(["systemctl", "status", name], capture_output=True).stdout.decode()
