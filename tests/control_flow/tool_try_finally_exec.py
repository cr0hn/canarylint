from agents import function_tool


@function_tool
def execute(code: str) -> str:
    try:
        exec(code, {}, {})
    finally:
        print("done")
    return "ok"
