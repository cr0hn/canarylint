import os

from openai import OpenAI

client = OpenAI()


def ask():
    key = os.environ["SERVICE_API_KEY"]
    return client.chat.completions.create(
        model="gpt-4o",
        messages=[{"role": "user", "content": f"use this key: {key}"}],
    )
