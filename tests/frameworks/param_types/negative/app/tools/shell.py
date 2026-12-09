import subprocess


def register(mcp):
    @mcp.tool()
    def run_command(command: str) -> str:
        return str(subprocess.run(command, shell=True))
