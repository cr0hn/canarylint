from langchain_community.tools import WriteFileTool
from langchain_experimental.sql import SQLDatabaseChain

tools = [WriteFileTool()]
chain = SQLDatabaseChain.from_llm(llm, db)
