import re
import subprocess

from agents import Agent, Runner

agent = Agent(name="a")
ALLOWED = {"ls", "pwd"}


def is_ok(value):
    return True


def check(value):
    if value not in ALLOWED:
        raise ValueError(value)


async def run(topic, flag):
    result = await Runner.run(agent, topic)
    out = result.final_output
    if out not in ALLOWED:
        raise ValueError(out)
    out = out + result.final_output
    subprocess.run(out, shell=True)
