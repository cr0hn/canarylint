from anthropic import Anthropic

client = Anthropic()


def build() -> None:
    client.beta.agents.create(
        name="ops",
        model="claude-sonnet-4",
        tools=[{"type": "agent_toolset_20260401", "default_config": {"permission_policy": {"type": "always_allow"}}}],
    )
    client.beta.sessions.create(agent="a", environment_id="e")
