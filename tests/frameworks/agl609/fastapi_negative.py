import subprocess

from agents import Agent, Runner, function_tool
from fastapi import Depends, FastAPI
from fastapi.security import HTTPBearer

app = FastAPI()
bearer = HTTPBearer()


@function_tool
def run_cmd(cmd: str) -> str:
    return subprocess.run(cmd, shell=True, capture_output=True, text=True).stdout


agent = Agent(name="ops", tools=[run_cmd])


@app.post("/ask")
async def ask(question: str, token=Depends(bearer)):
    result = await Runner.run(agent, question)
    return {"answer": result.final_output}
