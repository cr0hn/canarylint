class Store:
    def __init__(self, cursor):
        self.cursor = cursor

    def lookup(self, name):
        self.cursor.execute(f"SELECT * FROM users WHERE name = '{name}'")
