from autogen_agentchat.conditions import MaxMessageTermination
from autogen_agentchat.teams import RoundRobinGroupChat

team = RoundRobinGroupChat([], termination_condition=MaxMessageTermination(10))


async def go(task):
    return await team.run(task=task)
