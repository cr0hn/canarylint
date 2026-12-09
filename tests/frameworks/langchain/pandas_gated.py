from langchain_experimental.agents.agent_toolkits import create_pandas_dataframe_agent


def build(llm, df):
    return create_pandas_dataframe_agent(llm, df, allow_dangerous_code=False)
