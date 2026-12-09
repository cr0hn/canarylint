from langchain_core.tools import BaseTool


class ReadFile(BaseTool):
    name: str = "read_file"
    description: str = "Read a file"

    def _run(self, path: str) -> str:
        with open(path) as handle:
            return handle.read()
