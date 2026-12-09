import requests
from mem0 import Memory

memory = Memory()


def learn_from_page(url: str, user_id: str) -> None:
    page = requests.get(url, timeout=10).text
    memory.add(page, user_id=user_id)
