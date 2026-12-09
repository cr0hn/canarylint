import multiprocessing


def run_code(code, result):
    exec(code, {}, {})


def thread_code(result, code="print(1)"):
    exec(code)


class Runner:
    def _run_code(self, code, result):
        exec(code, {}, {})

    def start(self, code):
        multiprocessing.Process(target=self._run_code, args=("print(1)", code)).start()
