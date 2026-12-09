import subprocess


class Exec:
    @staticmethod
    def static_direct(command: str, timeout: int = 10):
        return subprocess.run(command, shell=True, timeout=timeout)

    @classmethod
    def class_direct(cls, command: str):
        return subprocess.run(command, shell=True)

    @staticmethod
    def static_reexported(command: str):
        return subprocess.run(command, shell=True)

    @staticmethod
    def static_passed(command: str, timeout: int = 10):
        return subprocess.run(command, shell=True, timeout=timeout)

    @classmethod
    def class_passed(cls, command: str):
        return subprocess.run(command, shell=True)
