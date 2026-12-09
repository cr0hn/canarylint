# scenario: the model answer feeds the helper, which composes SQL text executed
# without parameterization: AGL103 (model output in SQL; AGL302 is not co-reported
# when a specific rule owns the flow)
import sqlite3

from pydantic_ai import Agent

from retriever import collect

curator = Agent("openai:gpt-5", output_type=str)


def answer(question: str):
    reply = curator.run_sync(question).output
    conn = sqlite3.connect("app.db")
    return conn.execute(collect(reply, {"user": "demo"}))
