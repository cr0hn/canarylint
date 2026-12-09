from pydantic_ai import Agent
from pydantic_ai.common_tools.web_fetch import web_fetch_tool

agent = Agent("openai:gpt-4o", tools=[web_fetch_tool(allow_local_urls=True)])
