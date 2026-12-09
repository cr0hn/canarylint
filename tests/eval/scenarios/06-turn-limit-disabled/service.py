# scenario: the run turn limit is explicitly removed by passing the documented
# disable value of the openai-agents option on the run call: AGL501
from agents import Runner

from agent_defs import explorer


async def explore(task: str) -> None:
    await Runner.run(explorer, task, max_turns=None)
