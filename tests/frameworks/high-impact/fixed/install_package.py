import pip
from pydantic_ai import Agent, DeferredToolRequests

agent = Agent("openai:gpt-5", output_type=[str, DeferredToolRequests])


@agent.tool_plain(requires_approval=True)
def install_package(target: str) -> str:
    pip.main(["install", target])
    return "done"
