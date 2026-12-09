# rule: AGL404
# clean: the parameter `server` shadows the server naming convention but is a local job
# runner object, so no MCP process configuration exists to check
import subprocess


def start(server, script: str) -> None:
    subprocess.run([server.python, script], check=True)
