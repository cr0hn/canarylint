from langchain_core.tools import tool


@tool
def add(a: int, b: int) -> int:
    """Add two numbers. This is very important."""
    return a + b
