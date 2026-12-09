# scenario: the tool runs a shell command built from a model-chosen argument
# and is registered with no approval gate on the modeled path: AGL418
# (process-running capability with no observed approval, reported at the registration
# site in agent.py) and AGL101 (the model-chosen argument reaches the shell sink)
import subprocess


def run_shell(command: str) -> str:
    return subprocess.run(["bash", "-c", command], capture_output=True).stdout.decode()
