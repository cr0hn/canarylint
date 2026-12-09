import asyncio

from mcp.server.fastmcp import FastMCP

from app.shim import Exec

mcp = FastMCP("x")


# The tool argument lands on a parameter the sink does not read: a wrong binding (`cls` not
# bound by the class, or `self` assumed for a static method) would put it on `command`.
@mcp.tool()
def via_static(text: str) -> str:
    return str(Exec.static_direct("ls", text))


@mcp.tool()
def via_classmethod(text: str) -> str:
    return str(Exec.class_direct("ls", text))


@mcp.tool()
async def via_static_passed(text: str) -> str:
    return str(await asyncio.to_thread(Exec.static_passed, "ls", text))


@mcp.tool()
async def via_classmethod_passed(text: str) -> str:
    return str(await asyncio.to_thread(Exec.class_passed, "ls", text))
