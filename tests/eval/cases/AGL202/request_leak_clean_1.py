# rule: AGL202
# clean: only ordinary user content reaches the model request, so no secret source
# flows into it
from openai import OpenAI

client = OpenAI()


def ask(prompt: str) -> str:
    return client.responses.create(model="gpt-5", input=prompt).output_text
