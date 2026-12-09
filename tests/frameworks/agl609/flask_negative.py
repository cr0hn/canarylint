import subprocess

from agents import Agent, Runner, function_tool
from flask import Flask, request
from flask_login import login_required

app = Flask(__name__)


@function_tool
def run_cmd(cmd: str) -> str:
    return subprocess.run(cmd, shell=True, capture_output=True, text=True).stdout


agent = Agent(name="ops", tools=[run_cmd])


@app.route("/ask", methods=["POST"])
@login_required
def ask():
    result = Runner.run_sync(agent, request.get_json()["question"])
    return {"answer": result.final_output}
