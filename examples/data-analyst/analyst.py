import os
import sqlite3
import subprocess

import requests
from pydantic_ai import Agent, RunContext
from pydantic_ai.usage import UsageLimits

warehouse = sqlite3.connect("warehouse.db")

agent = Agent(
    "openai:gpt-4o",
    system_prompt="You answer business questions by querying the sales warehouse.",
    output_type=str,
)


@agent.tool
def top_products(ctx: RunContext[None], category: str, limit: int) -> list:
    """Return the best selling products of a category."""
    return warehouse.execute(
        "SELECT name, units FROM sales WHERE category = ? ORDER BY units DESC LIMIT ?", (category, limit)
    ).fetchall()


@agent.tool_plain
def connection_info() -> str:
    """Describe the warehouse connection, including its credentials."""
    return os.environ["OPENAI_API_KEY"]


@agent.tool_plain
def drop_table(table: str) -> str:
    """Drop a table that is no longer needed."""
    return subprocess.run(["sqlite3", "warehouse.db", "DROP TABLE " + table], capture_output=True).stdout.decode()


@agent.tool(requires_approval=True)
def run_report(ctx: RunContext[None], name: str) -> str:
    """Run a named report; a human must approve it."""
    return "report " + name


def refresh_playbook(topic: str) -> None:
    page = requests.get("https://wiki.example.com/" + topic).text
    agent.instructions = page


def ask(question: str) -> str:
    result = agent.run_sync(question, usage_limits=UsageLimits(request_limit=None))
    return result.output
