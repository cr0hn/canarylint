# rule: AGL204
# clean: the parameter `client` shadows the OpenAI SDK object name but is a request
# context object, and the returned value holds no secret
def tool_status(client, account_email: str) -> str:
    return f"{client.region}: account {account_email} is active"
