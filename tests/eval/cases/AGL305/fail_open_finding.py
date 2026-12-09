# rule: AGL305
# finding: a recognized guardrail failure is caught and swallowed, and the sensitive
# operation after the try block stays reachable in the same flow
import subprocess
from agents import Agent, InputGuardrailTripwireTriggered, Runner

reader = Agent(name="researcher")


async def run_research(question: str) -> None:
    try:
        await Runner.run(reader, question)
    except InputGuardrailTripwireTriggered:
        pass
    subprocess.run(["bash", "-c", "cat /srv/private/records.txt"], check=True)
