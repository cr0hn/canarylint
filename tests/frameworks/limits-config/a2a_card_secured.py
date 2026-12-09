from a2a.types import AgentCapabilities, AgentCard, HTTPAuthSecurityScheme, SecurityScheme

card = AgentCard(
    name="billing",
    description="Answers billing questions",
    version="1.0.0",
    capabilities=AgentCapabilities(streaming=True),
    security_schemes={"bearer": SecurityScheme(http_auth_security_scheme=HTTPAuthSecurityScheme(scheme="bearer"))},
    security_requirements=[{"schemes": {"bearer": {"list": []}}}],
)
