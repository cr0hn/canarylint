from app.tools import shell

_MODULES = [shell]


def register_all(mcp):
    for mod in _MODULES:
        mod.register(mcp)
