# rule: AGL404
# clean: the stdio server runs a fixed declarative filesystem tool executable with
# explicit arguments, the expected shape for an MCP process configuration
from mcp.client.stdio import StdioServerParameters

params = StdioServerParameters(
    command="npx", args=["-y", "@modelcontextprotocol/server-filesystem", "/srv/public"])


def build_config() -> dict:
    return {"command": params.command, "args": list(params.args)}
