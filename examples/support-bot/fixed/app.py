import sqlite3

from agents import Agent, Runner, function_tool

db = sqlite3.connect("support.db")


@function_tool
def lookup_orders(customer_email: str, status: str) -> list:
    """Return the orders of a customer filtered by status."""
    return db.execute("SELECT id, total, status FROM orders WHERE email = ? AND status = ?", (customer_email, status)).fetchall()


@function_tool
def escalate(topic: str) -> str:
    """Hand the conversation to the fixed billing specialist."""
    helper = Agent(name="billing", instructions="Resolve billing questions and summarise the outcome.")
    return helper.name + topic


support_agent = Agent(
    name="Support",
    instructions="You help customers with their orders. Be brief and polite.",
    model="gpt-4o",
    tools=[lookup_orders, escalate],
)


def handle(customer_email: str, message: str) -> str:
    result = Runner.run_sync(support_agent, message, max_turns=6)
    return result.final_output
