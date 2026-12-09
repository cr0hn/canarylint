from langchain_community.agent_toolkits import FileManagementToolkit

toolkit = FileManagementToolkit(root_dir="work", selected_tools=["read_file", "list_directory"])
