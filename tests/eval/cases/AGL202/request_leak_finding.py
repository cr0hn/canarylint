# rule: AGL202
# finding: a recognized secret source (the provider credential environment variable)
# is interpolated into the user turn of a model request
import os

from openai import OpenAI

client = OpenAI()


def ask_for_help(prompt: str) -> str:
    return client.responses.create(
        model="gpt-5",
        input=f"{prompt}\n\nAUTH_TOKEN={os.environ['OPENAI_API_KEY']}",
    ).output_text
