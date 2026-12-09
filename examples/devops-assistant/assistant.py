import subprocess

from langchain_community.chat_message_histories import RedisChatMessageHistory
from langchain_core.tools import tool
from langchain_openai import ChatOpenAI
from langgraph.prebuilt import create_react_agent

llm = ChatOpenAI(model="gpt-4o", api_key="sk-proj-4c81e0b7a3d95f26c8e1b0a7d4f39e62")

# One key for every operator: they all read and write the same conversation.
history = RedisChatMessageHistory("devops-chat", url="redis://localhost:6379")


@tool
def restart_service(service: str) -> str:
    """Restart a systemd service on the deploy host."""
    done = subprocess.run(["systemctl", "restart", service], capture_output=True, text=True, timeout=60)
    return done.stdout + done.stderr


@tool
def service_status(service: str) -> str:
    """Show the systemd status of a service."""
    done = subprocess.run(["systemctl", "status", service], capture_output=True, text=True)
    return done.stdout


agent = create_react_agent(llm, [restart_service, service_status])


def ask(question: str) -> str:
    out = agent.invoke({"messages": [("user", question)]}, {"recursion_limit": 10000})
    return out["messages"][-1].content
