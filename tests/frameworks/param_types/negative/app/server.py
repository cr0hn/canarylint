from mcp.server.fastmcp import FastMCP

from app.tools.files import register as register_files

mcp = FastMCP("x")


class Registry:
    def tool(self):
        return lambda f: f


def main():
    from app.tools import register_all

    # One caller passes something that is not a server: neither parameter is typed.
    register_all(mcp)
    register_all(Registry())
    register_files(Registry())
