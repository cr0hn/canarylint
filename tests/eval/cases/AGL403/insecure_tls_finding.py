# rule: AGL403
# finding: an AI/MCP client transport option explicitly disables certificate
# verification with a verify=False argument
from fastmcp import Client
from fastmcp.client.transports import StreamableHttpTransport

transport = StreamableHttpTransport("https://mcp.example.com", verify=False)


def open_session() -> None:
    Client(transport)
