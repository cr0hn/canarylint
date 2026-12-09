import sqlite3

from fakellm import ChatFake
from openai import OpenAI


class Store:
    def __init__(self, path):
        self.conn = sqlite3.connect(path)

    def find(self, q):
        cur = self.conn.cursor()
        return cur.execute(q)


class Bot:
    def __init__(self):
        self.llm = ChatFake(model="x")

    def ask(self, q):
        return self.llm.invoke(q)


def ask(client: OpenAI, prompt):
    return client.chat.completions.create(model="x", messages=[prompt])


r = ask(OpenAI(), "hi")
unknown = undefined_thing()
