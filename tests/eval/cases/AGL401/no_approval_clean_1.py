# rule: AGL401
# clean: the destructive tool is declared with the framework's human-approval flag, a
# recognized approval mechanism on the modeled path
from pydantic_ai import Agent

ops = Agent("openai:gpt-5")


@ops.tool_plain(requires_approval=True)
def revoke_session(user_id: str) -> str:
    return f"session of {user_id} revoked"
