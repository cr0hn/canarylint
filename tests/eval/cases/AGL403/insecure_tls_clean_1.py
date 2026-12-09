# rule: AGL403
# clean: the parameter `client` shadows the FastMCP client naming convention but is a
# plain HTTP session helper, so no AI/MCP transport option is configured
def probe(client, url: str) -> bool:
    return client.get(url).ok
