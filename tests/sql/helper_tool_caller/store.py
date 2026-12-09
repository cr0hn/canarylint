from agents import function_tool
from psycopg2 import connect


class Store:
    def __init__(self):
        self.client = connect(database="app")

    def delete_like(self, table, column, pattern):
        with self.client.cursor() as cur:
            cur.execute(f"DELETE FROM {table} WHERE {column} LIKE %s", (pattern,))


def purge(store, pattern):
    store.delete_like("documents", "document_id", pattern)


@function_tool
def drop_rows(store: Store, table: str, pattern: str):
    Store().delete_like(table, "document_id", pattern)
