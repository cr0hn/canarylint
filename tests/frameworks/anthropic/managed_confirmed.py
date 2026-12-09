from anthropic import Anthropic

client = Anthropic()


def build() -> None:
    client.beta.agents.create(
        name="ops",
        model="claude-sonnet-4",
        tools=[{"type": "agent_toolset_20260401", "default_config": {"permission_policy": {"type": "always_ask"}}}],
    )
    client.beta.sessions.create(
        agent="a", environment_id="e", budget={"type": "limit", "max_list_cost": 5}
    )
