# rule: AGL401
# finding: a recognized destructive operation (a directory tree deletion) is exposed as a
# tool with no observed approval mechanism on the modeled path
import shutil

from pydantic_ai import Agent

ops = Agent("openai:gpt-5")


@ops.tool_plain
def delete_workspace(path: str) -> str:
    shutil.rmtree(path)
    return "deleted"
