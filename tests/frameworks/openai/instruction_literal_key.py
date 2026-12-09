from openai import OpenAI

# dummy value, shaped like an OpenAI project key
PROVIDER_KEY = "sk-proj-9f4Kc2mQx7vN1sTzWd8Yb3Eh6J0rLpA5uC2iG4oXwDqM"
client = OpenAI()


def ask():
    return client.responses.create(
        model="gpt-4o", instructions="Use key " + PROVIDER_KEY, input="hello"
    )
