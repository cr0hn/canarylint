# rule: AGL304
# finding: the boolean result of a security validation is discarded as an unbound
# expression and the destructive operation runs unconditionally
import subprocess


def confirm_signature(code: str) -> bool:
    return code.startswith("signed:")


def run_cleanup(code: str) -> None:
    confirm_signature(code)
    subprocess.run(["rm", "-rf", "/tmp/build/" + code], check=True)
