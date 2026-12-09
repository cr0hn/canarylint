import subprocess

from langchain.chains import LLMChain


def run(chain):
    command = LLMChain.predict(chain, task="list files")
    subprocess.run(command, shell=True)
