from pathlib import Path

from crewai import Agent, Crew, Task
from crewai.tools import tool
from crewai_tools import CodeInterpreterTool, FileWriterTool, NL2SQLTool

# Model-written code runs directly in this process.
interpreter = CodeInterpreterTool(unsafe_mode=True)
# The model chooses any path the process can write to.
notes_writer = FileWriterTool()
# The model can run INSERT, UPDATE and DELETE on the database.
sales_db = NL2SQLTool(db_uri="postgresql://app@db/sales", allow_dml=True)


@tool("Save note")
def save_note(path: str, text: str) -> str:
    """Save a note at the given path."""
    # Any path, any content, and nobody approves the write.
    Path(path).write_text(text)
    return "saved"


researcher = Agent(
    role="Market researcher",
    goal="Collect and quantify facts about the topic",
    backstory="You work for a consultancy and always back claims with numbers.",
    tools=[interpreter, sales_db, notes_writer, save_note],
)

writer = Agent(
    role="Report writer",
    goal="Turn research into a one page brief",
    backstory="You write short, clear briefs for executives.",
)

research = Task(
    description="Research the topic: {topic}",
    expected_output="A bullet list of findings with figures",
    agent=researcher,
)
brief = Task(
    description="Write the brief from the findings",
    expected_output="A one page brief",
    agent=writer,
)

crew = Crew(agents=[researcher, writer], tasks=[research, brief])


def run(topic: str) -> str:
    return str(crew.kickoff(inputs={"topic": topic}))
