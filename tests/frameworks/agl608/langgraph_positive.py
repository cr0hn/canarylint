import httpx
from langgraph.store.memory import InMemoryStore

store = InMemoryStore()


def remember_page(user_id: str, url: str) -> None:
    page = httpx.get(url).text
    store.put(("memories", user_id), "page", {"text": page})
