from psycopg2 import connect

client = connect(database="app")


def delete_by_filters(request):
    with client.cursor() as cur:
        cur.execute(f"DELETE FROM documents WHERE author = '{request.author}'")
