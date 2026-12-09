# scenario-clean: the credential stays out of prompt text and log lines; the
# client is left on the SDK environment fallback and the prompt carries only
# ordinary content
from openai import OpenAI


def relay(alert: str) -> str:
    client = OpenAI()
    r = client.chat.completions.create(
        model="gpt-5",
        messages=[
            {"role": "developer", "content": "Relay alerts without echoing credentials."},
            {"role": "user", "content": alert},
        ],
    )
    return r.choices[0].message.content
