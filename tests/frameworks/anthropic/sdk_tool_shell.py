import subprocess

from claude_agent_sdk import create_sdk_mcp_server, tool


@tool("run", "Run a command", {"command": str})
async def run(args):
    out = subprocess.run(args["command"], shell=True, capture_output=True, text=True)
    return {"content": [{"type": "text", "text": out.stdout}]}


server = create_sdk_mcp_server(name="ops", tools=[run])
