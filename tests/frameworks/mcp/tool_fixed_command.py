import subprocess

from mcp.server.fastmcp import FastMCP

mcp = FastMCP("ops")


@mcp.tool()
def disk_usage() -> str:
    return subprocess.run(["df", "-h"], capture_output=True, text=True).stdout
