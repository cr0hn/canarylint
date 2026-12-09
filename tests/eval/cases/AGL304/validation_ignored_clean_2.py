# rule: AGL304
# clean: the parameter `client` shadows the SDK client naming convention but is a
# ticket store, so the destructive call has no AI-origin path and is not reported
import subprocess


def run_cleanup(client, code: str) -> None:
    assert client.ticket == code
    subprocess.run(["rm", "-rf", "/tmp/build/" + code], check=True)
