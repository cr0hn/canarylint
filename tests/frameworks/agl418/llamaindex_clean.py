import sqlite3

from llama_index.core.tools import FunctionTool


def count_tickets() -> str:
    conn = sqlite3.connect("tickets.db")
    cursor = conn.cursor()
    cursor.execute("SELECT count(*) FROM tickets")
    return str(cursor.fetchone())


tool = FunctionTool.from_defaults(count_tickets)
