import httpx
from langgraph.store.memory import InMemoryStore

store = InMemoryStore()


def remember_preference(user_id: str, preference: str) -> None:
    store.put(("memories", user_id), "preference", {"text": preference})


def page_length(url: str) -> int:
    return len(httpx.get(url).text)
