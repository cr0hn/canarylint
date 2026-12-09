import multiprocessing
import threading

from mcp.server.fastmcp import FastMCP

from app import execs

mcp = FastMCP("x")


@mcp.tool()
def via_process(code: str) -> str:
    # The model value lands in `result`, not in the executed `code`.
    multiprocessing.Process(target=execs.run_code, args=("print(1)", code)).start()
    return ""


@mcp.tool()
def via_thread(code: str) -> str:
    threading.Thread(target=execs.thread_code, args=(code,)).start()
    return ""


@mcp.tool()
def via_bound_method(code: str) -> str:
    execs.Runner().start(code)
    return ""
