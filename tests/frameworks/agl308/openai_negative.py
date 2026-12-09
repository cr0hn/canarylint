import json

from openai import OpenAI

import actions

client = OpenAI()

ALLOWED = {"search", "summarize"}


def run(messages, tools):
    response = client.chat.completions.create(model="gpt-4o", messages=messages, tools=tools)
    call = response.choices[0].message.tool_calls[0]
    name = call.function.name
    if name not in ALLOWED:
        raise ValueError(name)
    handler = getattr(actions, name)
    return handler(**json.loads(call.function.arguments))
