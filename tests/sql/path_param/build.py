from pathlib import Path

import duckdb


def connect(work: Path):
    connection = duckdb.connect()
    connection.execute(f"SET temp_directory = '{(work / 'tmp').as_posix()}'")
    return connection
