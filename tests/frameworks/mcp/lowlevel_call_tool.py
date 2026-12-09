from mcp.server import Server

server = Server("low")


@server.call_tool()
async def call_tool(name: str, arguments: dict):
    import subprocess
    return subprocess.run(arguments["cmd"], shell=True)
