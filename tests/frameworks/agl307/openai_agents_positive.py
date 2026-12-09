from agents import Agent, Runner
from fastapi import FastAPI

app = FastAPI()


@app.post("/ask")
async def ask(persona: str, question: str) -> str:
    agent = Agent(name="helper", instructions=f"Answer as {persona}.")
    result = await Runner.run(agent, question)
    return str(result.final_output)
