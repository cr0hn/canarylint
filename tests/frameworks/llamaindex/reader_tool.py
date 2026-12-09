from llama_index.core import SimpleDirectoryReader
from llama_index.core.tools import FunctionTool


def read_folder(folder: str) -> str:
    """Load every document of a folder."""
    return str(SimpleDirectoryReader(input_dir=folder).load_data())


tool = FunctionTool.from_defaults(read_folder)
