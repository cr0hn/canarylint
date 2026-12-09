from openai import OpenAI
from fastapi import FastAPI

app = FastAPI()
client = OpenAI()


@app.post("/chat")
def chat(persona: str, question: str) -> str:
    response = client.chat.completions.create(
        model="gpt-5",
        messages=[
            {"role": "system", "content": "You are a support assistant."},
            {"role": "user", "content": f"{persona}: {question}"},
        ],
    )
    return response.choices[0].message.content or ""
