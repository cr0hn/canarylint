# rule: AGL503
# clean: a direct SDK model call is outside the rule's framework scope, which per the
# backlog applies only where a framework option bounds agent runs
from openai import OpenAI

client = OpenAI()


def ask(prompt: str) -> str:
    return client.responses.create(model="gpt-5", input=prompt).output_text
