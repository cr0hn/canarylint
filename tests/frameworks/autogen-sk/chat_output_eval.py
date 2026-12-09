from autogen import AssistantAgent, UserProxyAgent

assistant = AssistantAgent("assistant", llm_config={"model": "gpt-4o"})
user = UserProxyAgent("user", code_execution_config=False)


def solve(task):
    result = user.initiate_chat(assistant, message=task)
    return eval(result.summary)
