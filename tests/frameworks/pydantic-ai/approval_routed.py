import subprocess

from pydantic_ai import Agent, DeferredToolRequests, RunContext

agent = Agent("openai:gpt-4o", output_type=[str, DeferredToolRequests])


@agent.tool(requires_approval=True)
def run_command(ctx: RunContext[None], command: str) -> str:
    return subprocess.run(["sh", "-c", "uptime"], capture_output=True, text=True).stdout


def main(question: str):
    return agent.run_sync(question).output
