# rule: AGL404
# finding: the MCP client configuration launches an interactive shell process, which
# violates the declared fixed-executable server policy
from mcp.client.stdio import StdioServerParameters

params = StdioServerParameters(command="/bin/bash", args=["-i"])


def build_config() -> dict:
    return {"command": params.command, "args": list(params.args)}
