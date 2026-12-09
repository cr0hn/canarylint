from agno.agent import Agent
from agno.tools.shell import ShellTools
from agno.tools.slack import SlackTools
from agno.tools.sql import SQLTools

agent = Agent(tools=[ShellTools(), SQLTools(db_url=DB_URL), SlackTools()])
