from langchain_core.tools import StructuredTool


def calculate(expression: str) -> str:
    return str(eval(expression))


calc = StructuredTool.from_function(func=calculate, name="calc", description="Calculate")
