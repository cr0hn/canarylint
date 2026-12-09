import redis
from pydantic_ai import Agent, DeferredToolRequests

agent = Agent("openai:gpt-5", output_type=[str, DeferredToolRequests])


@agent.tool_plain(requires_approval=True)
def wipe_cache(target: str) -> str:
    cache = redis.Redis()
    cache.flushall()
    return "done"
