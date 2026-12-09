from nemoguardrails import LLMRails, RailsConfig
from nemoguardrails.integrations.langchain.middleware import GuardrailsMiddleware

rails = LLMRails(RailsConfig.from_path("./config"))
middleware = GuardrailsMiddleware(config_path="./config", raise_on_violation=True)


async def handle(messages):
    return await rails.generate_async(messages=messages)
