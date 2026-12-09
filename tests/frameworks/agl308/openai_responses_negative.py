import json

from openai import OpenAI

client = OpenAI()


def lookup(city):
    return city


def run(prompt, tools):
    response = client.responses.create(model="gpt-4.1", input=prompt, tools=tools)
    for item in response.output:
        if item.type == "function_call" and item.name == "lookup":
            return lookup(**json.loads(item.arguments))
