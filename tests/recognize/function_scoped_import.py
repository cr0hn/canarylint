import os


def with_import():
    from openai import OpenAI

    client = OpenAI()
    out = client.responses.create(model="x", input="x").output_text
    os.system(out)


def without_import():
    client = OpenAI()
    out = client.responses.create(model="x", input="x").output_text
    os.system(out)
