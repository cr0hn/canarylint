import os

from agents import Agent, function_tool


def ensure_workdir(thread: str) -> str:
    path = os.path.join("/tmp/work", thread)
    os.makedirs(path, exist_ok=True)
    return path


@function_tool
def list_workdir(thread: str) -> str:
    return "\n".join(os.listdir(ensure_workdir(thread)))


agent = Agent(name="files", tools=[list_workdir])
