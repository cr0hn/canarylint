# scenario: the credential is logged and interpolated into the developer turn
# of a model request: AGL203 (secret in a log call inside the AI integration)
# and AGL202 (secret in the model request)
import logging

from openai import OpenAI

from credentials import PROVIDER_KEY

log = logging.getLogger(__name__)
client = OpenAI(api_key=PROVIDER_KEY)


def send(alert: str, key: str) -> str:
    log.info("notifying with key %s", key)
    r = client.chat.completions.create(
        model="gpt-5",
        messages=[
            {"role": "developer", "content": f"You relay alerts. TOKEN={key}"},
            {"role": "user", "content": alert},
        ],
    )
    return r.choices[0].message.content
