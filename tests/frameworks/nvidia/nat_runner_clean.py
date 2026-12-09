from nat.runtime.loader import load_workflow


async def main(question: str):
    async with load_workflow("workflow.yml") as manager:
        async with manager.session() as session:
            async with session.run(question) as runner:
                answer = await runner.result(to_type=str)
    return answer.strip()
