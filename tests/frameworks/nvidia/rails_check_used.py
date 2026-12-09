from nemoguardrails import Guardrails, RailsConfig

rails = Guardrails(RailsConfig.from_path("./config"))


def handle(messages):
    verdict = rails.check(messages)
    if verdict.status == "blocked":
        return "blocked"
    return rails.generate(messages=messages)
