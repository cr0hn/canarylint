from mcp.server.fastmcp import FastMCP

from app.tools.files import register as register_files

mcp = FastMCP("x")


def main():
    from app.tools import register_all

    register_all(mcp)
    register_files(mcp)
