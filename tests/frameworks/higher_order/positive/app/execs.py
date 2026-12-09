import subprocess


def shell_helper_to_thread(command: str, timeout: int = 10):
    return subprocess.run(command, shell=True, timeout=timeout)


def shell_helper_direct(command: str, timeout: int = 10):
    return subprocess.run(command, shell=True, timeout=timeout)


def shell_run_in_executor(command: str, timeout: int = 10):
    return subprocess.run(command, shell=True, timeout=timeout)


def shell_to_thread(command: str, timeout: int = 10):
    return subprocess.run(command, shell=True, timeout=timeout)


def shell_partial(command: str, timeout: int = 10):
    return subprocess.run(command, shell=True, timeout=timeout)


def shell_submit(command: str, timeout: int = 10):
    return subprocess.run(command, shell=True, timeout=timeout)


def shell_map(command: str, timeout: int = 10):
    return subprocess.run(command, shell=True, timeout=timeout)
