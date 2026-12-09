import subprocess

from mcp.server.fastmcp import FastMCP

mcp = FastMCP("ops")


@mcp.tool()
def run_report(name: str) -> str:
    return subprocess.run(f"report --name {name}", shell=True, capture_output=True, text=True).stdout
