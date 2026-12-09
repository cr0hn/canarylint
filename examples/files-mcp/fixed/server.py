import os
from pathlib import Path

from fastmcp import FastMCP
from fastmcp.server.auth import StaticTokenVerifier

mcp = FastMCP("workspace-files", auth=StaticTokenVerifier(tokens={os.environ["WORKSPACE_TOKEN"]: {"client_id": "agent", "scopes": []}}))

WORKSPACE = Path("/srv/workspace")


@mcp.tool
def read_file(path: str) -> str:
    """Read a text file from the workspace."""
    target = (WORKSPACE / path).resolve()
    if not target.is_relative_to(WORKSPACE):
        raise ValueError("path outside the workspace")
    return target.read_text()


@mcp.tool
def list_files(folder: str) -> list[str]:
    """List the files of a workspace folder."""
    target = (WORKSPACE / folder).resolve()
    if not target.is_relative_to(WORKSPACE):
        raise ValueError("path outside the workspace")
    return sorted(p.name for p in target.iterdir())


if __name__ == "__main__":
    mcp.run(transport="http")
