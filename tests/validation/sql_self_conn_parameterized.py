import sqlite3

from agents import Agent, Runner

agent = Agent(name="a")


class Store:
    def __init__(self):
        self.conn = sqlite3.connect("db.sqlite")

    async def save(self, topic):
        result = await Runner.run(agent, topic)
        out = result.final_output
        cur = self.conn.cursor()
        cur.execute("select * from t where a = ?", (out,))
