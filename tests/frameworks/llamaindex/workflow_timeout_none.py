from llama_index.core.workflow import StartEvent, StopEvent, Workflow, step


class Flow(Workflow):
    @step
    async def go(self, ev: StartEvent) -> StopEvent:
        return StopEvent(result="done")


flow = Flow(timeout=None)
direct = Workflow(timeout=None)
