from nemoguardrails import Guardrails, RailsConfig

rails = Guardrails(RailsConfig.from_path("./config"))


def handle(messages):
    rails.check(messages)
    return rails.generate(messages=messages)
