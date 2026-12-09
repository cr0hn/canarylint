# rule: AGL304
# clean: the validation enforces by raising, so a failed check can never reach the
# destructive operation, exactly the shape the rule excludes
import subprocess


class ConfirmationError(Exception):
    pass


def run_cleanup(code: str) -> None:
    if not code.startswith("signed:"):
        raise ConfirmationError("missing signature")
    subprocess.run(["rm", "-rf", "/tmp/build/" + code], check=True)
