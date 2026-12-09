import subprocess
from langchain.chains import LLMChain


def run(prompt, llm):
    chain = LLMChain(llm=llm, prompt=prompt)
    cmd = chain.predict(task="x")
    subprocess.run(cmd, shell=True)
