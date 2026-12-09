from crewai.tools import BaseTool


class RunCode(BaseTool):
    name: str = "run_code"
    description: str = "Run code"

    def _run(self, code: str) -> str:
        return self.execute(code)

    def execute(self, code: str) -> str:
        return exec(code)
