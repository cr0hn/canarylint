from crewai import Agent
from crewai_tools import DirectoryReadTool, FileWriterTool

writer = FileWriterTool()
lister = DirectoryReadTool()
clerk = Agent(role="clerk", goal="files", backstory="b", tools=[writer, lister])
