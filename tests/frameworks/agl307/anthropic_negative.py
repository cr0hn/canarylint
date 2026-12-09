import anthropic
from fastapi import FastAPI

app = FastAPI()
client = anthropic.Anthropic()


@app.post("/chat")
def chat(persona: str, question: str) -> str:
    message = client.messages.create(
        model="claude-sonnet-4-5",
        max_tokens=1024,
        system="Answer questions about the product.",
        messages=[{"role": "user", "content": persona + question}],
    )
    return message.content[0].text
