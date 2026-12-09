# scenario-clean: the same tripwire is propagated with raise, so the guarded
# operation is never reachable after a control failure, the shape AGL305 excludes
import subprocess

from agents import InputGuardrailTripwireTriggered, Runner
from guards import admin


async def run_job_safe(prompt: str) -> None:
    try:
        await Runner.run(admin, prompt)
    except InputGuardrailTripwireTriggered:
        raise
    subprocess.run(["bash", "-c", "rm -rf /tmp/staging/draft"], check=True)
