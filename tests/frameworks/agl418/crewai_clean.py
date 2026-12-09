from crewai.tools import BaseTool


class ReadNotes(BaseTool):
    name: str = "read_notes"
    description: str = "Read the notes file."

    def _run(self, path: str) -> str:
        with open(path) as handle:
            return handle.read()
