from claude_agent_sdk import AgentDefinition, ClaudeAgentOptions

options = ClaudeAgentOptions(
    agents={
        "reviewer": AgentDefinition(
            description="Reviews pull requests from outside contributors.",
            prompt="Review the diff and report problems.",
            tools=["Read", "Grep", "Glob"],
        ),
    },
)
