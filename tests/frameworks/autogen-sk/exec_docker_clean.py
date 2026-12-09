from autogen import AssistantAgent, UserProxyAgent

assistant = AssistantAgent("assistant", llm_config={"model": "gpt-4o"})
user = UserProxyAgent(
    "user",
    human_input_mode="NEVER",
    code_execution_config={"work_dir": "coding", "use_docker": True},
)
checker = UserProxyAgent("checker", human_input_mode="NEVER", code_execution_config=False)
