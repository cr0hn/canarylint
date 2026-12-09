# scenario: the HTTP transport for the remote MCP server disables certificate
# verification explicitly at the transport constructor: AGL403
from fastmcp.client.transports import StreamableHttpTransport

remote = StreamableHttpTransport("https://mcp.example.com", verify=False)
