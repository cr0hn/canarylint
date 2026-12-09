import sqlite3

from llama_index.core.tools import FunctionTool


def add_ticket(title: str) -> str:
    conn = sqlite3.connect("tickets.db")
    cursor = conn.cursor()
    cursor.execute("INSERT INTO tickets (title) VALUES (?)", (title,))
    conn.commit()
    return "added"


tool = FunctionTool.from_defaults(add_ticket)
