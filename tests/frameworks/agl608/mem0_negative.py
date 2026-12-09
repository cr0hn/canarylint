import requests
from mem0 import Memory

memory = Memory()


def remember_turn(question: str, answer: str, user_id: str) -> None:
    messages = [
        {"role": "user", "content": question},
        {"role": "assistant", "content": answer},
    ]
    memory.add(messages, user_id=user_id)


def page_length(url: str) -> int:
    return len(requests.get(url, timeout=10).text)
