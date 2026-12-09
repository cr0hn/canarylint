from langchain_nvidia_ai_endpoints import ChatNVIDIA

llm = ChatNVIDIA(model="meta/llama-3.1-8b-instruct", timeout=30)


def run(question: str):
    answer = llm.invoke(question)
    return answer.content.strip()
