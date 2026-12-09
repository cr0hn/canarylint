from crewai.tools import BaseTool


class ToolBase(BaseTool):
    name: str = "base"
    description: str = "base"
