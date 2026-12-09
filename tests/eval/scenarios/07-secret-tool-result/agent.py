# scenario: the secret-bearing tool result is then used in another model
# request; only AGL204 (at the tool) is deterministic, see label_notes
from pydantic_ai import Agent

from tools import ops

auditor = Agent("openai:gpt-5")


def audit(issue: str) -> str:
    token = ops.run_sync("fetch the current token").output
    return auditor.run_sync("explain " + issue + " using token=" + token).output
