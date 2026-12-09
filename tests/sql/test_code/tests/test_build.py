import duckdb


def test_copy(tmp_path):
    connection = duckdb.connect()
    connection.execute(f"COPY t TO '{tmp_path}/out.parquet'")
