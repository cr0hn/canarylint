from nemoguardrails import LLMRails, RailsConfig

rails = LLMRails(RailsConfig.from_path("./config"))


async def handle(messages):
    return await rails.generate_async(messages=messages, options={"rails": {"input": False}})
