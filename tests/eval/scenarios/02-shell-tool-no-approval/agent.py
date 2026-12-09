# scenario: the tool is registered on the agent although the declared
# capability allowlist names only search and read access, so the observed
# capability exceeds policy: AGL402
from pydantic_ai import Agent

from policy import ALLOWED_CAPABILITIES
from tools import run_shell

ops = Agent("openai:gpt-5", tools=[run_shell])
