from psycopg2 import connect

TABLE = "documents"
client = connect(database="app")


def upsert(doc_id, content):
    with client.cursor() as cur:
        cur.execute(
            f"INSERT INTO {TABLE} (id, content) VALUES (%s, %s)",
            (doc_id, content),
        )
