import os


def register(server):
    @server.tool()
    def remove(path: str) -> str:
        os.remove(path)
        return "ok"
