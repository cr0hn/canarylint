import anthropic

client = anthropic.Anthropic()


def search(query):
    return query


TOOLS = {"search": search}


def run(messages, tools):
    response = client.messages.create(
        model="claude-sonnet-4-5", max_tokens=1024, messages=messages, tools=tools
    )
    for block in response.content:
        if block.type == "tool_use":
            return TOOLS[block.name](**block.input)
