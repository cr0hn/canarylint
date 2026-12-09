import sqlite3

ALLOWED = {"status", "issue"}


def update_item(item_id, **changes):
    unknown = set(changes) - ALLOWED
    if unknown:
        raise ValueError(sorted(unknown))
    assignments = ",".join(f"{key}=?" for key in changes)
    conn = sqlite3.connect("x.db")
    conn.execute(f"UPDATE items SET {assignments} WHERE id=?", [*changes.values(), item_id])
