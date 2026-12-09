from agents import Agent, Runner
from fastapi import FastAPI

app = FastAPI()


@app.post("/ask")
async def ask(persona: str, question: str) -> str:
    agent = Agent(name="helper", instructions="Answer politely.")
    result = await Runner.run(agent, f"({persona}) {question}")
    return str(result.final_output)
