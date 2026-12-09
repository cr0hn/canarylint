# rule: AGL303
# clean: the parameter `mcp` shadows the FastMCP server object name but is a logging
# helper stub, so the function is not a tool boundary the rule can apply to
def append_audit(mcp, entry: str) -> None:
    with open("/var/log/audit.log", "a") as handle:
        handle.write(entry + "\n")
