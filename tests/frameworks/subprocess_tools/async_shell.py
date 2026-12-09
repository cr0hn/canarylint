import asyncio
import shlex

from agents import function_tool


@function_tool
async def run_shell(command: str) -> str:
    proc = await asyncio.create_subprocess_shell(command, stdout=asyncio.subprocess.PIPE)
    out, _ = await proc.communicate()
    return out.decode()


@function_tool
async def run_program(program: str, arg: str) -> str:
    proc = await asyncio.create_subprocess_exec(program, arg, stdout=asyncio.subprocess.PIPE)
    out, _ = await proc.communicate()
    return out.decode()


@function_tool
async def list_dir(folder: str) -> str:
    # A fixed program with a model-chosen argument and a quoted shell operand: no finding.
    proc = await asyncio.create_subprocess_exec("ls", folder, stdout=asyncio.subprocess.PIPE)
    quoted = await asyncio.create_subprocess_shell("ls " + shlex.quote(folder))
    await quoted.wait()
    out, _ = await proc.communicate()
    return out.decode()
