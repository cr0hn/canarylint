from llama_index.core.agent.workflow import FunctionAgent
from llama_index.llms.openai import OpenAI
from llama_index.tools.code_interpreter import CodeInterpreterToolSpec

spec = CodeInterpreterToolSpec()
tools = spec.to_tool_list()
agent = FunctionAgent(tools=tools, llm=OpenAI(model="gpt-4o"))
