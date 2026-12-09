# scenario: the runner passes the module-level credential into the notifier
from credentials import PROVIDER_KEY
from notifier import send


def notify(text: str) -> str:
    return send(text, PROVIDER_KEY)
