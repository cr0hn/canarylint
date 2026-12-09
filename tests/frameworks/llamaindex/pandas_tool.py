import pandas as pd
from llama_index.core.tools import FunctionTool
from llama_index.experimental.query_engine import PandasQueryEngine

df = pd.DataFrame({"a": [1, 2]})


def ask_table(question: str) -> str:
    """Answer a question about the table."""
    engine = PandasQueryEngine(df=df)
    return str(engine.query(question))


tool = FunctionTool.from_defaults(ask_table)
