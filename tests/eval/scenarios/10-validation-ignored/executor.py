# scenario: the boolean result of the security validation is discarded as an
# unbound expression while the destructive operation runs unconditionally: AGL304
import subprocess

from checks import confirm_signature


def prune_workspace(token: str, path: str) -> None:
    confirm_signature(token)
    subprocess.run(["bash", "-c", "rm -rf /srv/build/" + path], check=True)
