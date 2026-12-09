import json

from openai import OpenAI

import actions

client = OpenAI()


def run(messages, tools):
    response = client.chat.completions.create(model="gpt-4o", messages=messages, tools=tools)
    call = response.choices[0].message.tool_calls[0]
    handler = getattr(actions, call.function.name)
    return handler(**json.loads(call.function.arguments))
