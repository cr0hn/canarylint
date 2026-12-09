# scenario: the helper routes a model answer through a settings dict before it
# becomes SQL text, so the flow is: model -> helper -> dict value -> sink
import sqlite3

from settings import SETTINGS


def collect(value: str, extra: dict) -> str:
    parts = {**extra, "body": value}
    return SETTINGS["query_template"].replace("{body}", parts["body"])
