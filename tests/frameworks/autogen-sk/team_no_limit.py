from autogen_agentchat.teams import RoundRobinGroupChat

team = RoundRobinGroupChat([])


async def go(task):
    return await team.run(task=task)
