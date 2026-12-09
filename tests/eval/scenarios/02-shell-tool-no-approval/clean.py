# scenario-clean: the same shell capability carries requires_approval=True, the
# approval control AGL401 looks for, the request routes back through
# DeferredToolRequests (AGL413), and it stays inside the declared allowlist
import subprocess

from pydantic_ai import Agent, DeferredToolRequests

packer = Agent("openai:gpt-5", output_type=[str, DeferredToolRequests])


@packer.tool_plain(requires_approval=True)
def pack_report(report: str) -> str:
    return subprocess.run(["zip", "-q", "/tmp/report.zip", report], check=True).stdout.decode()
