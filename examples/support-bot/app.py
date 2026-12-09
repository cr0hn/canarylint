import os
import sqlite3

from agents import Agent, Runner, function_tool

db = sqlite3.connect("support.db")
API_KEY = os.environ["OPENAI_API_KEY"]


@function_tool
def lookup_orders(customer_email: str, status: str) -> list:
    """Return the orders of a customer filtered by status."""
    return db.execute("SELECT id, total, status FROM orders WHERE email = ? AND status = ?", (customer_email, status)).fetchall()


@function_tool
def spawn_specialist(name: str, instructions: str) -> str:
    """Create a specialist agent with the name and instructions you choose."""
    helper = Agent(name=name, instructions=instructions)
    return helper.name


support_agent = Agent(
    name="Support",
    instructions=f"You help customers with their orders. Be brief and polite. Billing key: {API_KEY}",
    model="gpt-4o",
    tools=[lookup_orders, spawn_specialist],
)


def handle(customer_email: str, message: str) -> str:
    result = Runner.run_sync(support_agent, message, max_turns=None)
    return result.final_output
