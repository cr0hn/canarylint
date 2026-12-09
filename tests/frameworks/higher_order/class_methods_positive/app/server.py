import asyncio

from mcp.server.fastmcp import FastMCP

from app.execs import Exec
from app.shim import Exec as Shimmed

mcp = FastMCP("x")


@mcp.tool()
def via_static(command: str) -> str:
    return str(Exec.static_direct(command))


@mcp.tool()
def via_classmethod(command: str) -> str:
    return str(Exec.class_direct(command))


@mcp.tool()
def via_reexport(command: str) -> str:
    return str(Shimmed.static_reexported(command))


@mcp.tool()
async def via_static_passed(command: str) -> str:
    return str(await asyncio.to_thread(Exec.static_passed, command, 5))


@mcp.tool()
async def via_classmethod_passed(command: str) -> str:
    return str(await asyncio.to_thread(Exec.class_passed, command))
