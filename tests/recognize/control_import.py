import os
from openai import OpenAI

client = OpenAI()
out = client.responses.create(model="x", input="x").output_text
os.system(out)
