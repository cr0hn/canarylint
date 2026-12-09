from pathlib import Path

from fastmcp import FastMCP

mcp = FastMCP("workspace-files")

WORKSPACE = Path("/srv/workspace")


@mcp.tool
def read_file(path: str) -> str:
    """Read a text file from the workspace."""
    return (WORKSPACE / path).read_text()


@mcp.tool
def list_files(folder: str) -> list[str]:
    """List the files of a workspace folder."""
    return sorted(p.name for p in (WORKSPACE / folder).iterdir())


if __name__ == "__main__":
    # Every interface, no authentication: anyone who reaches the port can call the tools.
    mcp.run(transport="http", host="0.0.0.0")
