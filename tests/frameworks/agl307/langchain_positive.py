from langchain.agents import create_agent
from fastapi import FastAPI

app = FastAPI()


@app.post("/ask")
def ask(persona: str, question: str) -> str:
    agent = create_agent("openai:gpt-5", tools=[], system_prompt="You are " + persona)
    result = agent.invoke({"messages": [{"role": "user", "content": question}]})
    return str(result["messages"][-1].content)
