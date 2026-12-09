from langchain_community.agent_toolkits.load_tools import load_tools
from langchain_community.agent_toolkits import FileManagementToolkit

tools = load_tools(["llm-math"])
files = FileManagementToolkit(root_dir="/srv/work", selected_tools=["read_file", "list_directory"]).get_tools()
