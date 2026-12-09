from langchain_community.tools import ShellTool


def build():
    return ShellTool(ask_human_input=True)
