import paramiko

from agents import Agent, function_tool


@function_tool(needs_approval=True)
def remote(host: str, command: str) -> str:
    client = paramiko.SSHClient()
    client.connect(host)
    _, stdout, _ = client.exec_command(command)
    return stdout.read().decode()


agent = Agent(name="ops", tools=[remote])
