from crewai import Agent
from crewai_tools import NL2SQLTool

sql = NL2SQLTool(db_uri="postgresql://ro@db/app", allow_dml=True)
analyst = Agent(role="analyst", goal="query", backstory="b", tools=[sql])
