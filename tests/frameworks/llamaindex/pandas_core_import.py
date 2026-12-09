import pandas as pd
from llama_index.core.query_engine import PandasQueryEngine

df = pd.DataFrame({"a": [1, 2]})
engine = PandasQueryEngine(df=df)
