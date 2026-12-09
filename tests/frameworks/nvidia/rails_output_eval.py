from nemoguardrails import LLMRails, RailsConfig

rails = LLMRails(RailsConfig.from_path("./config"))


def handle(messages):
    reply = rails.generate(messages=messages)
    return eval(reply["content"])
