from agents import function_tool


def run_snippet(code):
    try:
        exec(code, {}, {})
    except Exception as error:
        return str(error)


@function_tool
def execute(code: str) -> str:
    return run_snippet(code)
