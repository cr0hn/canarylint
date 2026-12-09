# scenario: the runner starts the unbounded debate run
from loop import argue


def start_debate(topic: str) -> None:
    argue(topic)
