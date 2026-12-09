# rule: AGL418
# clean: the tool only reads a file; reading is not a capability this rule reports
from pydantic_ai import Agent

ops = Agent("openai:gpt-5")


@ops.tool_plain
def read_notes(path: str) -> str:
    with open(path, "r") as handle:
        return handle.read()
