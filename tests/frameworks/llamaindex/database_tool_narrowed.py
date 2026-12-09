from llama_index.tools.database import DatabaseToolSpec

spec = DatabaseToolSpec(uri="sqlite:///app.db")
tools = spec.to_tool_list(spec_functions=["list_tables", "describe_tables"])
