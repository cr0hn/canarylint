from crewai.tools import BaseTool


class AgentTool(BaseTool):
    name: str = "agent_tool"
    description: str = "d"


class Unrelated:
    def _run(self, command: str) -> None:
        import os
        os.system(command)
