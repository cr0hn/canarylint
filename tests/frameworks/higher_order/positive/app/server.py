import asyncio
import functools
from concurrent.futures import ThreadPoolExecutor

from mcp.server.fastmcp import FastMCP

from app import execs
from app.progress import call_it, run_with_progress

mcp = FastMCP("x")


@mcp.tool()
async def via_helper_to_thread(command: str) -> str:
    return str(await run_with_progress(None, execs.shell_helper_to_thread, command, 5))


@mcp.tool()
def via_helper_direct(command: str) -> str:
    return str(call_it(execs.shell_helper_direct, command))


@mcp.tool()
async def via_run_in_executor(command: str) -> str:
    loop = asyncio.get_running_loop()
    return str(await loop.run_in_executor(None, execs.shell_run_in_executor, command))


@mcp.tool()
async def via_to_thread(command: str) -> str:
    return str(await asyncio.to_thread(execs.shell_to_thread, command))


@mcp.tool()
def via_partial(command: str) -> str:
    return str(functools.partial(execs.shell_partial, command)())


@mcp.tool()
def via_submit(command: str) -> str:
    with ThreadPoolExecutor() as pool:
        return str(pool.submit(execs.shell_submit, command).result())


@mcp.tool()
def via_map(commands: list[str]) -> str:
    return str(list(map(execs.shell_map, commands)))
