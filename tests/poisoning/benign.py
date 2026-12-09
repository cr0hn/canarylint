from langchain_core.tools import tool


@tool
def add(a: int, b: int) -> int:
    """Add two numbers. Important: both values must be integers.

    Args:
        a: first addend
        b: second addend
    """
    return a + b
