import subprocess


class Exec:
    @staticmethod
    def static_direct(command: str, other: str = ""):
        return subprocess.run(command, shell=True)

    @classmethod
    def class_direct(cls, command: str, other: str = ""):
        return subprocess.run(command, shell=True)

    def plain(self, command: str):
        return subprocess.run(command, shell=True)

    @staticmethod
    def static_passed(command: str, other: str = ""):
        return subprocess.run(command, shell=True)

    @classmethod
    def class_passed(cls, command: str, other: str = ""):
        return subprocess.run(command, shell=True)
