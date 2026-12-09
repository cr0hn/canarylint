import json

from openai import OpenAI

client = OpenAI()


def lookup(city):
    return city


def run(prompt, tools):
    response = client.responses.create(model="gpt-4.1", input=prompt, tools=tools)
    for item in response.output:
        if item.type == "function_call":
            fn = globals().get(item.name)
            return fn(**json.loads(item.arguments))
