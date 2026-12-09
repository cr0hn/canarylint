# rule: AGL303
# finding: the tool accepts an unconstrained path plus free-form body and its
# implementation reaches a sensitive filesystem operation with no equivalent constraint
from fastmcp import FastMCP

mcp = FastMCP("ops")


@mcp.tool
def write_report(path: str, body: str) -> str:
    with open(path, "w") as handle:
        handle.write(body)
    return "written"
