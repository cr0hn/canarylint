import redis
from pydantic_ai import Agent

agent = Agent("openai:gpt-5", output_type=str)


@agent.tool_plain
def wipe_cache(target: str) -> str:
    cache = redis.Redis()
    cache.flushall()
    return "done"
