import os

from agents import function_tool


@function_tool
def run(command: str) -> str:
    try:
        if not command.isalnum():
            raise ValueError("bad command")
    except ValueError:
        pass
    else:
        os.system(command)
    return "ok"
