from autogen_agentchat.agents import CodeExecutorAgent
from autogen_ext.code_executors.docker import DockerCommandLineCodeExecutor

agent = CodeExecutorAgent("executor", code_executor=DockerCommandLineCodeExecutor())
