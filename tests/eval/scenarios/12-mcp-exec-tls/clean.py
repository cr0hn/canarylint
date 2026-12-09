# scenario-clean: verification is pinned to a corporate CA bundle (a supported
# verify value, AGL403 clean boundary) and the server is pinned to a fixed,
# non-interactive executable (AGL404 clean boundary)
from fastmcp.client.transports import StreamableHttpTransport
from mcp.client.stdio import StdioServerParameters

search_server = StdioServerParameters(
    command="/usr/local/bin/docs-server", args=["--read-only"]
)
pinned = StreamableHttpTransport("https://mcp.example.com", verify="/etc/ssl/corp-ca.pem")
