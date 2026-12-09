from langchain.chains import ConversationChain
from langchain.memory import ConversationBufferWindowMemory
from langchain_openai import ChatOpenAI

llm = ChatOpenAI(model="gpt-4o-mini", max_tokens=800, timeout=30)
chat = ConversationChain(llm=llm, memory=ConversationBufferWindowMemory(k=10))
