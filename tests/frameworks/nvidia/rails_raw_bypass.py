from langchain_nvidia_ai_endpoints import ChatNVIDIA
from nemoguardrails import LLMRails, RailsConfig


def handle(question: str):
    rails = LLMRails(RailsConfig.from_path("./config"))
    llm = ChatNVIDIA(model="meta/llama-3.1-8b-instruct", timeout=30)
    return llm.invoke(question).content
