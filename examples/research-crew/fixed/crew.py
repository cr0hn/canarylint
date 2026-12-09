import statistics

from crewai import Agent, Crew, Task
from crewai.tools import tool
from crewai_tools import NL2SQLTool

# Read-only database user; notes stay in the task output instead of files.
sales_db = NL2SQLTool(db_uri="postgresql://readonly@db/sales")


@tool("Compute statistic")
def compute_stat(name: str, values: list[float]) -> str:
    """Compute mean, median or stdev of a list of numbers."""
    functions = {"mean": statistics.mean, "median": statistics.median, "stdev": statistics.stdev}
    if name not in functions:
        return "unknown statistic"
    return str(functions[name](values))


researcher = Agent(
    role="Market researcher",
    goal="Collect and quantify facts about the topic",
    backstory="You work for a consultancy and always back claims with numbers.",
    tools=[compute_stat, sales_db],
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
