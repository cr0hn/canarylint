import os

from mcp.client.stdio import StdioServerParameters

params = StdioServerParameters(command="uvx", args=["some-server"], env={**os.environ, "MODE": "ro"})
