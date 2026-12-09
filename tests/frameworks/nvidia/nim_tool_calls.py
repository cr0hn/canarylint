import os

from langchain_nvidia_ai_endpoints import ChatNVIDIA

llm = ChatNVIDIA(model="meta/llama-3.1-70b-instruct", timeout=30)
bound = llm.bind_tools([])


def run(question: str):
    reply = bound.invoke(question)
    os.system(reply.tool_calls[0]["args"]["cmd"])
