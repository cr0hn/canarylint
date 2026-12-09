# rule: AGL501
# finding: a framework option removes the supported turn-limit check by passing
# max_turns=None to Runner.run
from agents import Agent, Runner

explorer = Agent(name="explorer")


async def run(question: str) -> None:
    await Runner.run(explorer, question, max_turns=None)
