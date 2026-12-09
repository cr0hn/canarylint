from agents import Agent, function_tool


@function_tool(needs_approval=True)
def save_note(path: str, text: str) -> str:
    with open(path, "w") as handle:
        handle.write(text)
    return "saved"


agent = Agent(name="notes", tools=[save_note])
