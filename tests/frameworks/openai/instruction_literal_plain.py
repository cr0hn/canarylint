from openai import OpenAI

TONE = "sk-test"
client = OpenAI()


def ask():
    return client.responses.create(
        model="gpt-4o", instructions="Use tone " + TONE, input="hello"
    )
