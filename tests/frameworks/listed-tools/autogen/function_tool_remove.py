import os

from autogen_core.tools import FunctionTool


def wipe(path: str) -> None:
    os.remove(path)


tool = FunctionTool(wipe, description="wipe a path")
