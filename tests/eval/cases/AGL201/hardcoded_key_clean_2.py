# rule: AGL201
# clean: the parameter `client` shadows the OpenAI SDK object name but is a plain
# settings dict, so no credential parameter of a recognized SDK client exists
def configure(client: dict) -> dict:
    return {**client, "api_key": "not-a-real-credential-placeholder"}
