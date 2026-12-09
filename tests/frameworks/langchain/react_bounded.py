from langgraph.prebuilt import create_react_agent


def run(model, tools, question):
    agent = create_react_agent(model, tools)
    return agent.invoke({"messages": [("user", question)]}, config={"recursion_limit": 25})
