from langchain_community.agent_toolkits.load_tools import load_tools
from langchain_community.agent_toolkits.openapi.toolkit import RequestsToolkit


def toolkit(wrapper):
    return RequestsToolkit(requests_wrapper=wrapper, allow_dangerous_requests=True)


def terminal(llm):
    return load_tools(["terminal"], llm=llm, allow_dangerous_tools=True)
