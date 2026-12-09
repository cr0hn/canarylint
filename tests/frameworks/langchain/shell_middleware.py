from langchain.agents import create_agent
from langchain.agents.middleware import ShellToolMiddleware


def build(model):
    shell = ShellToolMiddleware(workspace_root="/work")
    return create_agent(model, tools=[], middleware=[shell])
