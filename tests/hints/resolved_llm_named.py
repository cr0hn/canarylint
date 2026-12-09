from mylib import llm


def work(question):
    code = llm.predict(question)
    return eval(code)
