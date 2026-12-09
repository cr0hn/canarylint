import os
import openai as oa

client = oa.OpenAI()
out = client.responses.create(model="x", input="x").output_text
os.system(out)
