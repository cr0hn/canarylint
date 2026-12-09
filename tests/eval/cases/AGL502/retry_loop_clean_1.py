# rule: AGL502
# clean: the model-call loop is provably bounded by a finite range counter, a shape the
# rule excludes
from openai import OpenAI

client = OpenAI()


def refine(topic: str) -> str:
    text = topic
    for _attempt in range(3):
        r = client.responses.create(model="gpt-5", input=text)
        text = r.output_text
    return text
