# rule: AGL303
# clean: the tool input is narrowed to a single annotated string and the sink path is a
# constant fixed by the implementation, a recognized equivalent constraint
from fastmcp import FastMCP

mcp = FastMCP("ops")


@mcp.tool
def append_audit(entry: str) -> str:
    with open("/var/log/audit.log", "a") as handle:
        handle.write(entry + "\n")
    return "ok"
