import os

from openai import OpenAI

client = OpenAI()


def ask():
    key = os.environ["SERVICE_API_KEY"]
    return client.responses.create(
        model="gpt-4o", instructions="Use key " + key, input="key=" + key
    )
