from nemoguardrails.integrations.langchain.middleware import GuardrailsMiddleware

middleware = GuardrailsMiddleware(config_path="./config", raise_on_violation=False)
