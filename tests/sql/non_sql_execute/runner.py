class Task:
    def execute(self, payload):
        return payload


def run(request):
    Task().execute(request.body)
