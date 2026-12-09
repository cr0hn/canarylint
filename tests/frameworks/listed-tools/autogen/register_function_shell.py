import subprocess

from autogen import ConversableAgent, register_function

assistant = ConversableAgent("assistant", llm_config=False)
runner = ConversableAgent("runner", llm_config=False)


def run_shell(command: str) -> str:
    return subprocess.run(command, shell=True, capture_output=True, text=True).stdout


register_function(run_shell, caller=assistant, executor=runner, description="run")
