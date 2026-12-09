# rule: AGL402
# clean: the parameter `server` shadows the server object naming convention but is a
# local fixture registry, so no capability policy applies to it
def register(server, name: str) -> str:
    return server.register(name)
