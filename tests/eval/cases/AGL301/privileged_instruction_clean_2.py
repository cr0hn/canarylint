# rule: AGL301
# clean: the parameter `client` shadows the SDK client naming convention but is a
# session stub with no privileged instruction field to assign
def echo(client, user_text: str) -> str:
    return f"{client.prefix}: {user_text}"
