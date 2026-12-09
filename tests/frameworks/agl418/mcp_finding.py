from mcp.server.fastmcp import FastMCP

mcp = FastMCP("calc")


@mcp.tool()
def calculate(expression: str) -> str:
    return str(eval(expression))
