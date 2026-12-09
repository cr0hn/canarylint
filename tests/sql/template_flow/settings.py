# scenario: static configuration the notes assistant loads at import time

# The settings map is compiled from literals only: no model output reaches it.
SETTINGS = {
    "db_path": "app.db",
    "query_template": "SELECT * FROM notes WHERE body LIKE '%{body}%'",
}
