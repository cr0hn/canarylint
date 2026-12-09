# scenario-clean: the validation enforces by raising, so a failed check can
# never reach the destructive operation, exactly the shape AGL304 excludes
import subprocess

from checks import confirm_signature


def prune_archive(token: str, path: str) -> None:
    if not confirm_signature(token):
        raise PermissionError("cleanup without a signed ticket")
    subprocess.run(["rm", "-rf", "/srv/archive/" + path], check=True)
