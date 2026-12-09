import os

from openai import OpenAI

client = OpenAI()


def main():
    out = client.responses.create(model="x", input="x").output_text
    try:
        raise ValueError(out)
    except ValueError as error:
        os.system(str(error))
