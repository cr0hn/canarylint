# rule: AGL403
# clean: the transport pins the corporate CA bundle, so certificate verification stays
# enabled instead of being disabled
from fastmcp.client.transports import StreamableHttpTransport

transport = StreamableHttpTransport("https://mcp.example.com",
                                    verify="/etc/corporate-ca.pem")
