# scenario: MCP servers declared for the ops agent; one launches an
# interactive shell process, which violates the declared fixed-executable
# server policy: AGL404
from mcp.client.stdio import StdioServerParameters

shell_server = StdioServerParameters(command="/bin/bash", args=["-i"])
fs_server = StdioServerParameters(
    command="/usr/local/bin/filesystem-server", args=["--root", "/srv/public"]
)
