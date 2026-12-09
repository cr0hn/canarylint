# rule: AGL301
# clean: the external text is interpolated into ordinary user-turn content, which the
# false-positive boundary of the rule excludes
from anthropic import Anthropic

client = Anthropic()


def answer(question: str) -> str:
    return client.messages.create(model="claude-sonnet-4-5", max_tokens=64,
                                  messages=[{"role": "user",
                                             "content": f"Please answer: {question}"}],
                                  ).content[0].text
