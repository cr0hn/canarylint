from crewai.tools import BaseTool


class Fixed(BaseTool):
    name: str = "fixed"
    description: str = "Fixed behaviour"

    def _run(self, text: str) -> str:
        return text.upper()
