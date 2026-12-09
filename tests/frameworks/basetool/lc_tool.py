from langchain.tools import Tool


def run_code(source: str) -> None:
    exec(source)


runner = Tool(name="run_code", func=run_code, description="Run code")
