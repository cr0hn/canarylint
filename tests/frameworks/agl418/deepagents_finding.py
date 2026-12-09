from deepagents import create_deep_agent
from deepagents.backends import LocalShellBackend

agent = create_deep_agent(backend=LocalShellBackend(root_dir="."), interrupt_on={"execute": False})
