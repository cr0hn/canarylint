# rule: AGL501
# clean: the Anthropic SDK exposes no run-limit option at all (verified in the direct
# SDK research), so a plain SDK call cannot disable a framework limit
from anthropic import Anthropic

client = Anthropic()


def reply(prompt: str) -> str:
    return client.messages.create(model="claude-sonnet-4-5", max_tokens=16,
                                  messages=[{"role": "user", "content": prompt}],
                                  ).content[0].text
