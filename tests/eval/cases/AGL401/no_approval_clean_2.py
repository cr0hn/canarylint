# rule: AGL401
# clean: the parameter `client` shadows the SDK client naming convention but is a plain
# ticket store, so the destructive call is not on any modeled agent path
def purge(client) -> str:
    return client.execute("DROP TABLE tmp_tickets")
