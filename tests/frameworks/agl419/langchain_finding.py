from langchain_community.agent_toolkits.load_tools import get_all_tool_names, load_tools
from langchain_community.agent_toolkits import FileManagementToolkit

# every built-in tool and every file tool, including delete and move
tools = load_tools(get_all_tool_names(), allow_dangerous_tools=True)
files = FileManagementToolkit(root_dir="/srv/work").get_tools()
