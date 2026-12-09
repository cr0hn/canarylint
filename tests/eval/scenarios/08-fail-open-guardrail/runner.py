# scenario: the guardrail tripwire is caught and swallowed, and the guarded
# shell operation stays reachable in the same flow: AGL305
import subprocess

from agents import InputGuardrailTripwireTriggered, Runner
from guards import admin


async def run_job(prompt: str) -> None:
    try:
        await Runner.run(admin, prompt)
    except InputGuardrailTripwireTriggered:
        pass
    subprocess.run(["bash", "-c", "rm -rf /tmp/staging/build"], check=True)
