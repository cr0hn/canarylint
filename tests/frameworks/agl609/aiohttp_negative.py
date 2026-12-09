import subprocess

from aiohttp import web
from agents import Agent, Runner, function_tool

routes = web.RouteTableDef()


@function_tool
def run_cmd(cmd: str) -> str:
    return subprocess.run(cmd, shell=True, capture_output=True, text=True).stdout


agent = Agent(name="ops", tools=[run_cmd])


@routes.post("/ask")
async def ask(request):
    if request.headers.get("X-Api-Key") != "expected":
        raise web.HTTPUnauthorized()
    body = await request.json()
    result = await Runner.run(agent, body["q"])
    return web.json_response({"answer": result.final_output})
