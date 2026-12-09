from crewai import Agent, Crew, Task
from fastapi import FastAPI

app = FastAPI()


@app.post("/research")
def research(persona: str, question: str) -> str:
    analyst = Agent(role="analyst", goal="Summarise market news.", backstory="Senior analyst.")
    task = Task(description="Answer: {question}", expected_output="A summary.", agent=analyst)
    return str(Crew(agents=[analyst], tasks=[task]).kickoff(inputs={"question": persona + question}))
