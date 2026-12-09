from agents import Agent, function_tool


@function_tool
def save_note(text: str) -> str:
    """Save a note."""
    with open("notes.txt", "a") as handle:
        handle.write(text)
    return "saved"


agent = Agent(name="assistant", tools=[save_note])
