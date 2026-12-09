import os
import subprocess

from langchain.agents import create_agent
from langchain.agents.middleware import HumanInTheLoopMiddleware
from langchain_community.chat_message_histories import RedisChatMessageHistory
from langchain_core.tools import tool
from langchain_openai import ChatOpenAI
from langgraph.checkpoint.memory import InMemorySaver

llm = ChatOpenAI(model="gpt-4o", api_key=os.environ["OPENAI_API_KEY"])


def history_for(tenant_id: str, operator_id: str) -> RedisChatMessageHistory:
    return RedisChatMessageHistory(f"{tenant_id}:{operator_id}", url="redis://localhost:6379")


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


# A human approves every tool call before it runs.
review = HumanInTheLoopMiddleware(interrupt_on={"restart_service": True, "service_status": True})
agent = create_agent(llm, tools=[restart_service, service_status], middleware=[review], checkpointer=InMemorySaver())


def ask(question: str, thread_id: str) -> str:
    config = {"recursion_limit": 25, "configurable": {"thread_id": thread_id}}
    out = agent.invoke({"messages": [("user", question)]}, config)
    return out["messages"][-1].content
