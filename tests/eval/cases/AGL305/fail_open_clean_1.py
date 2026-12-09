# rule: AGL305
# clean: the guardrail failure is re-raised so the flow stops, and the sensitive
# operation is not reachable after a caught control failure
from agents import Agent, InputGuardrailTripwireTriggered, Runner

reader = Agent(name="researcher")


async def run_research(question: str) -> None:
    try:
        await Runner.run(reader, question)
    except InputGuardrailTripwireTriggered:
        raise
    open("/srv/private/records.txt").read()
