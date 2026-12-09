import os
from openai import OpenAI


class Fake:
    def responses(self):
        return None


OpenAI = Fake  # the import is replaced by a local value
client = OpenAI()
out = client.responses.create(model="x", input="x").output_text
os.system(out)
