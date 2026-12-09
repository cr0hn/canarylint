import subprocess

from llama_index.core.tools import FunctionTool
from llama_index.core.workflow import Context, HumanResponseEvent, InputRequiredEvent


async def run_command(ctx: Context, command: str) -> str:
    """Run a shell command after a human approves it."""
    answer = await ctx.wait_for_event(
        HumanResponseEvent, waiter_event=InputRequiredEvent(prefix=command)
    )
    if answer.response != "yes":
        return "denied"
    return subprocess.run(command, shell=True, capture_output=True, text=True).stdout


tool = FunctionTool.from_defaults(fn=run_command)
