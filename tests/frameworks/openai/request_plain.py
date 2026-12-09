import os

from openai import OpenAI

client = OpenAI()


def ask():
    region = os.environ.get("DEPLOY_REGION", "eu")
    return client.chat.completions.create(
        model="gpt-4o",
        messages=[{"role": "user", "content": f"region {region}"}],
    )
