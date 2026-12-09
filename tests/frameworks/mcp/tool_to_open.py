from mcp.server.fastmcp import FastMCP

mcp = FastMCP("files")


@mcp.tool()
def read_note(path: str) -> str:
    with open(path) as handle:
        return handle.read()
