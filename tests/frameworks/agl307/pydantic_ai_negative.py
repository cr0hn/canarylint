from pydantic_ai import Agent
from fastapi import FastAPI

app = FastAPI()


@app.post("/ask")
async def ask(persona: str, question: str) -> str:
    agent = Agent("openai:gpt-5", system_prompt="You are a support assistant.")
    result = await agent.run(persona + question)
    return result.output
