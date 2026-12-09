from a2a.types import AgentCapabilities, AgentCard

card = AgentCard(
    name="billing",
    description="Answers billing questions",
    version="1.0.0",
    capabilities=AgentCapabilities(streaming=True),
)
