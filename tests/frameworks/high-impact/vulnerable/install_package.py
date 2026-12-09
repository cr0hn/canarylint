import pip
from pydantic_ai import Agent

agent = Agent("openai:gpt-5", output_type=str)


@agent.tool_plain
def install_package(target: str) -> str:
    pip.main(["install", target])
    return "done"
