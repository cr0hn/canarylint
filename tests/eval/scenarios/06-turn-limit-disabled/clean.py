# scenario-clean: the turn limit is a finite number (the SDK default itself is
# 10), an explicit bound the rule excludes
from agents import Runner

from agent_defs import reader


async def read_summary(query: str) -> None:
    await Runner.run(reader, query, max_turns=10)
